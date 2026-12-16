//! Duels between two tracks and the Elo ratings they give (ADR 0001,
//! `RecordDuel`): what a pair is picked from, the ranking, and deciding a
//! duel.

use std::collections::HashMap;

use tape_core::ops::{OperationKind, wire};
use tape_core::{AlbumId, BlobId, DuelOutcome, Elo, TrackArtists, TrackId};
use turso::{Connection, Row, params, params_from_iter};

use crate::util::{i64_to_u32, invalid_id, option_blob, read_track_artists, track_artist_columns};
use crate::{Catalog, CatalogError};

/// Cursor for decisions in local append order. Keep one per open library.
#[derive(Default)]
pub struct DuelHistory {
    position: i64,
}

async fn store_rating(connection: &Connection, id: TrackId, elo: Elo) -> Result<(), CatalogError> {
    connection
        .prepare_cached(
            "UPDATE tracks SET elo = ?1, elo_duels = ?2
             WHERE id = ?3 AND (elo IS NOT ?1 OR elo_duels IS NOT ?2)",
        )
        .await?
        .execute(params![i64::from(elo.rating), i64::from(elo.duels), id.0])
        .await?;
    Ok(())
}

/// A locally authored operation sorts after everything already observed.
pub(crate) async fn apply_local_duel(
    connection: &Connection,
    left: TrackId,
    right: TrackId,
    outcome: DuelOutcome,
) -> Result<(), CatalogError> {
    let mut rows = connection
        .query(
            "SELECT a.elo, a.elo_duels, b.elo, b.elo_duels
             FROM tracks a, tracks b WHERE a.id = ?1 AND b.id = ?2",
            [left.0.as_str(), right.0.as_str()],
        )
        .await?;
    let row = rows
        .next()
        .await?
        .ok_or_else(|| CatalogError::Corrupt("missing duel participant".into()))?;
    let (a, b) = Elo::duel(read_elo(&row, 0)?, read_elo(&row, 2)?, outcome);
    drop(rows);
    store_rating(connection, left, a).await?;
    store_rating(connection, right, b).await
}

/// A late decision can affect every subsequent opponent. Replay in version
/// order, including deleted participants, then update only surviving rows.
pub(crate) async fn replay_duels(connection: &Connection) -> Result<(), CatalogError> {
    let mut rows = connection
        .query(
            "SELECT device, sequence, timestamp, kind, body FROM operations WHERE kind = ?1",
            [i64::from(wire::RECORD_DUEL_KIND)],
        )
        .await?;
    let mut duels = Vec::new();
    while let Some(row) = rows.next().await? {
        let op = crate::log::decode_row(&row)?;
        if let OperationKind::RecordDuel {
            left,
            right,
            outcome,
        } = op.kind
        {
            duels.push((op.version(), op.id.sequence, left, right, outcome));
        }
    }
    drop(rows);
    duels.sort_unstable_by_key(|&(version, seq, ..)| (version, seq));
    let mut ratings = HashMap::new();
    for (_, _, left, right, outcome) in duels {
        let (a, b) = Elo::duel(
            ratings.get(&left).copied(),
            ratings.get(&right).copied(),
            outcome,
        );
        ratings.insert(left, a);
        ratings.insert(right, b);
    }
    for (id, elo) in ratings {
        store_rating(connection, id.into(), elo).await?;
    }
    Ok(())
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
    pub on_device: bool,
    pub elo: Option<Elo>,
}

/// The best-rated tracks, and how many have a rating.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Ranking {
    pub tracks: Vec<RatedTrack>,
    pub rated: u64,
    /// All recorded decisions, including those involving deleted tracks.
    pub duels: u64,
}

/// The columns [`read_rated_track`] reads.
fn rated_track_columns() -> String {
    format!(
        "id, title, album_id, album, cover_blob_id, blob_id, elo, elo_duels, duration_seconds, on_device, {}",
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
        on_device: row.get::<i64>(9)? != 0,
        artists: read_track_artists(row, 10)?,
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
    /// Eligible IDs, including tracks that have never dueled; with
    /// `on_device`, only those whose file is on this device.
    pub async fn duel_candidates(&self, on_device: bool) -> Result<Vec<TrackId>, CatalogError> {
        let sql = if on_device {
            "SELECT id FROM tracks WHERE on_device = 1"
        } else {
            "SELECT id FROM tracks"
        };
        let mut rows = self.inner.readers.query(sql, ()).await?;
        let mut candidates = Vec::new();
        while let Some(row) = rows.next().await? {
            candidates.push(TrackId(row.get(0)?));
        }
        Ok(candidates)
    }

    /// Read decisions since the last successful read in local log order.
    pub async fn read_duels(
        &self,
        history: &mut DuelHistory,
    ) -> Result<Vec<(TrackId, TrackId, DuelOutcome)>, CatalogError> {
        let mut rows = self
            .inner
            .readers
            .query(
                "SELECT device, sequence, timestamp, kind, body, position FROM operations
             WHERE position > ?1 AND kind = ?2 ORDER BY position",
                [history.position, i64::from(wire::RECORD_DUEL_KIND)],
            )
            .await?;
        let mut position = history.position;
        let mut changes = Vec::new();
        while let Some(row) = rows.next().await? {
            position = row.get(5)?;
            let op = crate::log::decode_row(&row)?;
            if let OperationKind::RecordDuel {
                left,
                right,
                outcome,
            } = op.kind
            {
                changes.push((left.into(), right.into(), outcome));
            }
        }
        history.position = position;
        Ok(changes)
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
                "SELECT COUNT(*), (SELECT COUNT(*) FROM operations WHERE kind = ?1) FROM tracks WHERE elo IS NOT NULL",
                [i64::from(wire::RECORD_DUEL_KIND)],
            )
            .await?;
        let (rated, duels) = match rows.next().await? {
            Some(row) => (row.get::<i64>(0)?, row.get::<i64>(1)?),
            None => (0, 0),
        };
        Ok(Ranking {
            tracks,
            rated: rated.max(0) as u64,
            duels: duels.max(0) as u64,
        })
    }

    /// Record one decision unless either participant was deleted meanwhile.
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
        let decision = OperationKind::RecordDuel {
            left: crate::catalog::track_op_id(left)?,
            right: crate::catalog::track_op_id(right)?,
            outcome,
        };
        match self.write(vec![decision]).await {
            Ok(_) | Err(CatalogError::NotFound(_)) => Ok(()),
            Err(error) => Err(error),
        }
    }
}
