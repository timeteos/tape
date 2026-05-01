use serde::{Deserialize, Serialize};
use tape_app::PlayerViewModel;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum PlaybackStatusDto {
    Stopped,
    Playing,
    Paused,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlayerDto {
    pub track_id: Option<String>,
    pub title: String,
    pub artist: String,
    pub album: Option<String>,
    pub status: PlaybackStatusDto,
    pub position_ms: u64,
    pub duration_ms: Option<u64>,
    pub artwork_path: Option<String>,
}

impl From<PlayerViewModel> for PlayerDto {
    fn from(value: PlayerViewModel) -> Self {
        Self {
            track_id: value.track_id.map(|id| id.0),
            title: value.title,
            artist: value.artist,
            album: value.album,
            status: value.status.into(),
            position_ms: value.position_ms,
            duration_ms: value.duration_ms,
            artwork_path: value.artwork_path.map(|path| path.display().to_string()),
        }
    }
}

impl From<tape_playback::PlaybackStatus> for PlaybackStatusDto {
    fn from(value: tape_playback::PlaybackStatus) -> Self {
        match value {
            tape_playback::PlaybackStatus::Stopped => Self::Stopped,
            tape_playback::PlaybackStatus::Playing => Self::Playing,
            tape_playback::PlaybackStatus::Paused => Self::Paused,
        }
    }
}
