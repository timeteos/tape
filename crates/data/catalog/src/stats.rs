//! Listening statistics, read from `plays` (ADR 0001, `RecordPlay`).
//!
//! Local time is `at_ms / 1000 + utc_offset_seconds`: one offset for the
//! whole range, so days and hours across a daylight saving change are off
//! by the change.
use turso::{Connection, IntoParams, params};

use crate::{Catalog, CatalogError};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StatsBucket {
    Day,
    Month,
}

/// A row of a ranking, or a bucket of the chart.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct StatsEntry {
    pub name: String,
    /// What else names it (an album's artist), or empty.
    pub detail: String,
    /// Listens for the rankings, seconds for buckets, devices and
    /// `top_tracks_by_time`.
    pub value: i64,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ListeningStats {
    pub seconds: i64,
    pub listens: i64,
    /// Distinct tracks listened to.
    pub tracks: i64,
    /// Distinct local days with any play.
    pub days: i64,
    pub library_tracks: i64,
    /// Named `YYYY-MM-DD` or `YYYY-MM`, in order; empty ones are missing.
    pub buckets: Vec<StatsEntry>,
    pub artists: Vec<StatsEntry>,
    pub albums: Vec<StatsEntry>,
    /// By listens.
    pub top_tracks: Vec<StatsEntry>,
    /// By seconds heard: a long track listened to a few times can lead.
    pub top_tracks_by_time: Vec<StatsEntry>,
    pub devices: Vec<StatsEntry>,
}

/// One listen, for an export.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Listen {
    /// When the play ended.
    pub at_ms: i64,
    /// Heard.
    pub seconds: i64,
    pub title: String,
    pub artists: String,
    pub album: Option<String>,
    pub duration_seconds: u32,
    pub device: String,
}

impl Catalog {
    /// Statistics over the plays of `[from_ms, to_ms)`.
    pub async fn listening_stats(
        &self,
        from_ms: i64,
        to_ms: i64,
        utc_offset_seconds: i32,
        bucket: StatsBucket,
    ) -> Result<ListeningStats, CatalogError> {
        let reader = self.inner.readers.lease().await?;
        let mut rows = reader
            .query(
                r#"SELECT COALESCE(SUM(seconds), 0), COUNT(*),
                          COUNT(DISTINCT track_id),
                          COUNT(DISTINCT date(at_ms / 1000 + ?3, 'unixepoch')),
                          (SELECT COUNT(*) FROM tracks)
                   FROM plays WHERE at_ms >= ?1 AND at_ms < ?2"#,
                params![from_ms, to_ms, utc_offset_seconds],
            )
            .await?;
        let row = rows.next().await?.expect("an aggregate gives one row");
        let mut stats = ListeningStats {
            seconds: row.get(0)?,
            listens: row.get(1)?,
            tracks: row.get(2)?,
            days: row.get(3)?,
            library_tracks: row.get(4)?,
            ..ListeningStats::default()
        };
        drop(rows);

        let format = match bucket {
            StatsBucket::Day => "%Y-%m-%d",
            StatsBucket::Month => "%Y-%m",
        };
        stats.buckets = entries(
            &reader,
            &format!(
                r#"SELECT strftime('{format}', at_ms / 1000 + ?3, 'unixepoch'), '', SUM(seconds)
                   FROM plays WHERE at_ms >= ?1 AND at_ms < ?2
                   GROUP BY 1 ORDER BY 1"#
            ),
            params![from_ms, to_ms, utc_offset_seconds],
        )
        .await?;
        // A listen counts for each artist of the track.
        stats.artists = entries(
            &reader,
            &format!(
                r#"SELECT {}, '', COUNT(*)
                   FROM plays p JOIN {} ON t.track_id = p.track_id
                   WHERE p.at_ms >= ?1 AND p.at_ms < ?2
                   GROUP BY t.artist_key
                   ORDER BY 3 DESC, 1 LIMIT 5"#,
                crate::grouping::artist_label("MIN(t.artist_name)"),
                crate::grouping::artist_tracks("t", None),
            ),
            params![from_ms, to_ms],
        )
        .await?;
        stats.albums = entries(
            &reader,
            r#"SELECT COALESCE(t.album, 'Unknown album'),
                      COALESCE(t.album_artist, t.artist_1, 'Unknown artist'),
                      COUNT(*)
               FROM plays p JOIN tracks t ON t.id = p.track_id
               WHERE p.at_ms >= ?1 AND p.at_ms < ?2
               GROUP BY t.album_id
               ORDER BY 3 DESC, 1 LIMIT 5"#,
            params![from_ms, to_ms],
        )
        .await?;
        stats.top_tracks = top_tracks(&reader, "COUNT(*)", from_ms, to_ms).await?;
        stats.top_tracks_by_time = top_tracks(&reader, "SUM(p.seconds)", from_ms, to_ms).await?;
        stats.devices = entries(
            &reader,
            r#"SELECT COALESCE(d.name, 'Unknown device'), '', SUM(p.seconds)
               FROM plays p LEFT JOIN devices d ON d.id = p.device
               WHERE p.at_ms >= ?1 AND p.at_ms < ?2
               GROUP BY p.device HAVING SUM(p.seconds) > 0
               ORDER BY 3 DESC, 1"#,
            params![from_ms, to_ms],
        )
        .await?;

        Ok(stats)
    }

    /// When the library's first listen ended.
    pub async fn first_listen_at_ms(&self) -> Result<Option<i64>, CatalogError> {
        let reader = self.inner.readers.lease().await?;
        let mut rows = reader.query("SELECT MIN(at_ms) FROM plays", ()).await?;
        let row = rows.next().await?.expect("an aggregate gives one row");
        Ok(row.get(0)?)
    }

    /// Every listen of `[from_ms, to_ms)`, oldest first.
    pub async fn listens(&self, from_ms: i64, to_ms: i64) -> Result<Vec<Listen>, CatalogError> {
        let reader = self.inner.readers.lease().await?;
        let mut rows = reader
            .query(
                &format!(
                    r#"SELECT p.at_ms, p.seconds, t.title, t.album, t.duration_seconds,
                              COALESCE(d.name, 'Unknown device'), {}
                       FROM plays p JOIN tracks t ON t.id = p.track_id
                       LEFT JOIN devices d ON d.id = p.device
                       WHERE p.at_ms >= ?1 AND p.at_ms < ?2
                       ORDER BY p.at_ms, p.id"#,
                    crate::util::track_artist_columns("t")
                ),
                params![from_ms, to_ms],
            )
            .await?;
        let mut listens = Vec::new();
        while let Some(row) = rows.next().await? {
            listens.push(Listen {
                at_ms: row.get(0)?,
                seconds: row.get(1)?,
                title: row.get(2)?,
                album: row.get(3)?,
                duration_seconds: crate::util::i64_to_u32(row.get(4)?, "duration")?,
                device: row.get(5)?,
                artists: crate::util::read_track_artists(&row, 6)?.display(),
            });
        }
        Ok(listens)
    }
}

/// The five tracks with the most `value` (an aggregate over `plays p`), with
/// their artists.
async fn top_tracks(
    connection: &Connection,
    value: &str,
    from_ms: i64,
    to_ms: i64,
) -> Result<Vec<StatsEntry>, CatalogError> {
    let mut rows = connection
        .query(
            &format!(
                r#"SELECT t.title, {value}, {}
                   FROM plays p JOIN tracks t ON t.id = p.track_id
                   WHERE p.at_ms >= ?1 AND p.at_ms < ?2
                   GROUP BY t.id
                   ORDER BY 2 DESC, 1 LIMIT 5"#,
                crate::util::track_artist_columns("t")
            ),
            params![from_ms, to_ms],
        )
        .await?;
    let mut tracks = Vec::new();
    while let Some(row) = rows.next().await? {
        tracks.push(StatsEntry {
            name: row.get(0)?,
            detail: crate::util::read_track_artists(&row, 2)?.display(),
            value: row.get(1)?,
        });
    }
    Ok(tracks)
}

/// The rows of a query giving name, detail and value.
async fn entries(
    connection: &Connection,
    sql: &str,
    params: impl IntoParams,
) -> Result<Vec<StatsEntry>, CatalogError> {
    let mut rows = connection.query(sql, params).await?;
    let mut entries = Vec::new();
    while let Some(row) = rows.next().await? {
        entries.push(StatsEntry {
            name: row.get(0)?,
            detail: row.get(1)?,
            value: row.get(2)?,
        });
    }
    Ok(entries)
}
