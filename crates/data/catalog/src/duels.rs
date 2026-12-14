//! Duels between two tracks and the Elo ratings they give (ADR 0001,
//! `SetTrackField`): what a pair is picked from, the ranking, and deciding a
//! duel.

use tape_core::ops::{OperationKind, Timestamp, TrackValue};
use tape_core::{AlbumId, BlobId, DuelOutcome, Elo, TrackArtists, TrackId};
use turso::{Row, params_from_iter};

use crate::util::{
    i64_to_u32, invalid_id, now_ms, option_blob, read_track_artists, track_artist_columns,
};
use crate::{Catalog, CatalogError};

/// What a duel's pair is picked by: a track's rating and how well the user
/// knows it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DuelCandidate {
    pub id: TrackId,
    pub elo: Option<Elo>,
    pub listens: u64,
}

/// A track as a duel or the ranking shows it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RatedTrack {
    pub id: TrackId,
    pub title: String,
    pub artists: TrackArtists,
    pub album_id: AlbumId,
    pub album: Option<String>,
    pub cover_art: Option<BlobId>,
    /// Its audio file.
    pub blob_id: BlobId,
    pub duration_seconds: u32,
    pub elo: Option<Elo>,
}

/// The best-rated tracks, and how many have a rating.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Ranking {
    pub tracks: Vec<RatedTrack>,
    pub rated: u64,
    /// Duels decided: half the sum of the rated tracks' duels (a concurrent
    /// duel on another device that lost to a later one is not counted).
    pub duels: u64,
}

/// The columns [`read_rated_track`] reads.
fn rated_track_columns() -> String {
    format!(
        "id, title, album_id, album, cover_blob_id, blob_id, elo, elo_duels, duration_seconds, {}",
        track_artist_columns("tracks")
    )
}

fn read_rated_track(row: &Row) -> Result<RatedTrack, CatalogError> {
    Ok(RatedTrack {
        id: TrackId(row.get(0)?),
        title: row.get(1)?,
        album_id: AlbumId(row.get(2)?),
        album: row.get(3)?,
        cover_art: option_blob(row.get(4)?)?,
        blob_id: BlobId::parse_text(&row.get::<String>(5)?).map_err(invalid_id)?,
        elo: read_elo(row, 6)?,
        duration_seconds: i64_to_u32(row.get(8)?, "duration")?,
        artists: read_track_artists(row, 9)?,
    })
}

/// The Elo rating of a row that selects `elo, elo_duels` from column `first`.
pub(crate) fn read_elo(row: &Row, first: usize) -> Result<Option<Elo>, CatalogError> {
    let rating = row.get::<Option<i64>>(first)?;
    let duels = row.get::<Option<i64>>(first + 1)?;
    let (Some(rating), Some(duels)) = (rating, duels) else {
        return Ok(None);
    };
    Ok(Some(Elo {
        rating: u16::try_from(rating)
            .map_err(|_| CatalogError::Corrupt(format!("Elo rating out of range: {rating}")))?,
        duels: i64_to_u32(duels, "elo_duels")?,
    }))
}

impl Catalog {
    /// Every track, with what picking a duel needs of it.
    pub async fn duel_candidates(&self) -> Result<Vec<DuelCandidate>, CatalogError> {
        let mut rows = self
            .inner
            .readers
            .query("SELECT id, elo, elo_duels, listens FROM tracks", ())
            .await?;
        let mut candidates = Vec::new();
        while let Some(row) = rows.next().await? {
            candidates.push(DuelCandidate {
                id: TrackId(row.get(0)?),
                elo: read_elo(&row, 1)?,
                listens: row.get::<i64>(3)?.max(0) as u64,
            });
        }
        Ok(candidates)
    }

    /// These tracks, in this order; a track the catalog no longer has is
    /// left out.
    pub async fn rated_tracks(&self, ids: &[TrackId]) -> Result<Vec<RatedTrack>, CatalogError> {
        if ids.is_empty() {
            return Ok(Vec::new());
        }
        let placeholders = vec!["?"; ids.len()].join(", ");
        let params: Vec<String> = ids.iter().map(|id| id.0.clone()).collect();
        let mut rows = self
            .inner
            .readers
            .query(
                &format!(
                    "SELECT {} FROM tracks WHERE id IN ({placeholders})",
                    rated_track_columns()
                ),
                params_from_iter(params),
            )
            .await?;
        let mut found = Vec::new();
        while let Some(row) = rows.next().await? {
            found.push(read_rated_track(&row)?);
        }
        Ok(ids
            .iter()
            .filter_map(|id| found.iter().find(|track| &track.id == id).cloned())
            .collect())
    }

    /// The `limit` best-rated tracks, best first (ties by fewer duels, then
    /// id), and the totals of every rated track.
    pub async fn ranking(&self, limit: u32) -> Result<Ranking, CatalogError> {
        let reader = self.inner.readers.lease().await?;
        let mut rows = reader
            .query(
                &format!(
                    "SELECT {} FROM tracks WHERE elo IS NOT NULL
                     ORDER BY elo DESC, elo_duels, id LIMIT ?1",
                    rated_track_columns()
                ),
                [i64::from(limit)],
            )
            .await?;
        let mut tracks = Vec::new();
        while let Some(row) = rows.next().await? {
            tracks.push(read_rated_track(&row)?);
        }
        drop(rows);
        let mut rows = reader
            .query(
                "SELECT COUNT(*), COALESCE(SUM(elo_duels), 0) FROM tracks WHERE elo IS NOT NULL",
                (),
            )
            .await?;
        let (rated, duels) = match rows.next().await? {
            Some(row) => (row.get::<i64>(0)?, row.get::<i64>(1)?),
            None => (0, 0),
        };
        Ok(Ranking {
            tracks,
            rated: rated.max(0) as u64,
            duels: (duels.max(0) / 2) as u64,
        })
    }

    /// Rates `left` and `right` by what the user decided between them, from
    /// their ratings as they are now, read under the author lock: two duels
    /// decided quickly do not both start from the same rating. Nothing is
    /// written if either track was deleted meanwhile.
    pub async fn decide_duel(
        &self,
        left: &TrackId,
        right: &TrackId,
        outcome: DuelOutcome,
    ) -> Result<(), CatalogError> {
        if left == right {
            return Err(CatalogError::InvalidInput(
                "A track cannot duel itself".into(),
            ));
        }
        let ids = [
            crate::catalog::track_op_id(left)?,
            crate::catalog::track_op_id(right)?,
        ];
        let mut author = self.lock_author().await;
        let mut rows = self
            .inner
            .connection
            .query(
                "SELECT id, elo, elo_duels FROM tracks WHERE id IN (?1, ?2)",
                [left.0.as_str(), right.0.as_str()],
            )
            .await?;
        let (mut left_elo, mut right_elo) = (None, None);
        while let Some(row) = rows.next().await? {
            let elo = Some(read_elo(&row, 1)?);
            if row.get::<String>(0)? == left.0 {
                left_elo = elo;
            } else {
                right_elo = elo;
            }
        }
        drop(rows);
        let (Some(left_elo), Some(right_elo)) = (left_elo, right_elo) else {
            return Ok(());
        };
        let (left_elo, right_elo) = Elo::duel(left_elo, right_elo, outcome);
        let kinds = ids
            .into_iter()
            .zip([left_elo, right_elo])
            .map(|(track, elo)| OperationKind::SetTrackField {
                track,
                value: TrackValue::Elo(Some(elo)),
            })
            .collect();
        self.write_locked(&mut author, Timestamp(now_ms()), kinds)
            .await
            .map(drop)
    }
}
