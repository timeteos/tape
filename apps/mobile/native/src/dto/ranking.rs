use serde::{Deserialize, Serialize};
use tape_app::{Duel, RankedTrackViewModel, RankingViewModel};

use crate::dto::ArtworkDto;

/// `tape_app::RankingViewModel`: the duel shown and the tracks ranked by
/// their Elo ratings. Read on `showRanking`, again after each duel.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RankingDto {
    /// Whether it was read since the library opened.
    pub loaded: bool,
    /// `None` with fewer than two tracks.
    pub duel: Option<DuelDto>,
    /// The best-rated tracks, best first.
    pub ranking: Vec<RankedTrackDto>,
    /// How many tracks have a rating.
    pub rated: u64,
    /// How many duels were decided.
    pub duels: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DuelDto {
    pub left: RankedTrackDto,
    pub right: RankedTrackDto,
}

/// A track of the ranking or of a duel. The duel's waveform is the
/// desktop's alone.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RankedTrackDto {
    pub id: String,
    pub title: String,
    pub artist: String,
    pub album_id: String,
    pub album: Option<String>,
    /// Its cover; only in a duel.
    pub artwork: Option<ArtworkDto>,
    /// Its audio file is on this phone.
    pub local: bool,
    /// Its Elo rating; `None` until its first duel.
    pub rating: Option<u16>,
    pub duels: u32,
    pub duration_ms: u64,
    /// Where its preview is (ms); only in a duel. It moves from there while
    /// `preview_playing`.
    pub preview_ms: u64,
    pub preview_playing: bool,
}

impl From<RankingViewModel> for RankingDto {
    fn from(view: RankingViewModel) -> Self {
        Self {
            loaded: view.loaded,
            duel: view.duel.map(DuelDto::from),
            ranking: view.ranking.into_iter().map(RankedTrackDto::from).collect(),
            rated: view.rated,
            duels: view.duels,
        }
    }
}

impl From<Duel> for DuelDto {
    fn from(duel: Duel) -> Self {
        Self {
            left: duel.left.into(),
            right: duel.right.into(),
        }
    }
}

impl From<RankedTrackViewModel> for RankedTrackDto {
    fn from(track: RankedTrackViewModel) -> Self {
        Self {
            artwork: track.artwork.as_ref().map(ArtworkDto::from),
            id: track.id.0,
            title: track.title,
            artist: track.artist,
            album_id: track.album_id.0,
            album: track.album,
            local: track.local,
            rating: track.rating,
            duels: track.duels,
            duration_ms: track.duration_ms,
            preview_ms: track.preview.now().min(track.duration_ms),
            preview_playing: track.preview.moving,
        }
    }
}
