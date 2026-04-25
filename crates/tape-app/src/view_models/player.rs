use std::path::PathBuf;

use tape_core::TrackId;
use tape_playback::PlaybackStatus;

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct PlayerViewModel {
    pub track_id: Option<TrackId>,
    pub title: String,
    pub artist: String,
    pub album: Option<String>,
    pub status: PlaybackStatus,
    pub position_ms: u64,
    pub duration_ms: Option<u64>,
    pub artwork_path: Option<PathBuf>,
}

impl PlayerViewModel {
    pub fn has_track(&self) -> bool {
        self.track_id.is_some()
    }
}
