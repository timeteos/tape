use serde::{Deserialize, Serialize};
use tape_app::{PlaybackState, PlayerVersion, PlayerViewModel};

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
    pub version: PlayerVersion,
    pub track_id: Option<String>,
    pub title: String,
    pub artist: String,
    /// The artist's page.
    pub artist_id: Option<String>,
    pub album: Option<String>,
    /// The album's page.
    pub album_id: Option<String>,
    pub status: PlaybackStatusDto,
    pub position_ms: u64,
    /// When `position_ms` was true, in ms since the Unix epoch.
    pub position_at_ms: u64,
    /// Whether the position moves (playing and not interrupted).
    pub position_moving: bool,
    pub duration_ms: Option<u64>,
    pub artwork_path: Option<String>,
    /// The cover's original file, when it is on this phone: the player shows
    /// it across the screen, where the thumbnail would blur.
    pub cover_path: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(feature = "uniffi", derive(uniffi::Enum))]
pub enum WidgetTransport {
    Play,
    Pause,
    Next,
    Previous,
}

#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg_attr(feature = "uniffi", derive(uniffi::Record))]
pub struct WidgetPlayerDto {
    pub title: String,
    pub artist: String,
    pub album: Option<String>,
    /// True only while playback position is actively advancing (false when paused, stopped, or interrupted).
    pub playing: bool,
    /// Path to the existing 256px artwork thumbnail, if cached on disk.
    pub artwork_path: Option<String>,
}

impl WidgetPlayerDto {
    pub fn from_view(player: Option<&PlayerViewModel>) -> Option<Self> {
        let player = player.filter(|p| p.track_id.is_some())?;
        Some(Self {
            title: player.title.clone(),
            artist: player.artist.clone(),
            album: player.album.clone(),
            playing: player.position.moving,
            artwork_path: player
                .artwork_path
                .as_ref()
                .map(|path| path.display().to_string()),
        })
    }
}

impl From<PlayerViewModel> for PlayerDto {
    fn from(value: PlayerViewModel) -> Self {
        Self {
            version: value.version,
            track_id: value.track_id.map(|id| id.0),
            title: value.title,
            artist: value.artist,
            artist_id: value.artist_id.map(|id| id.0),
            album: value.album,
            album_id: value.album_id.map(|id| id.0),
            status: value.state.into(),
            position_ms: value.position.ms,
            position_at_ms: epoch_ms_of(value.position.at),
            position_moving: value.position.moving,
            duration_ms: value.duration_ms,
            artwork_path: value.artwork_path.map(|path| path.display().to_string()),
            cover_path: value.cover_path.map(|path| path.display().to_string()),
        }
    }
}

fn epoch_ms_of(at: std::time::Instant) -> u64 {
    let now = std::time::Instant::now();
    let system_now = std::time::SystemTime::now();
    let system_at = system_now
        .checked_sub(now.saturating_duration_since(at))
        .unwrap_or(system_now);
    system_at
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| duration.as_millis() as u64)
        .unwrap_or(0)
}

impl From<PlaybackState> for PlaybackStatusDto {
    fn from(value: PlaybackState) -> Self {
        match value {
            PlaybackState::Stopped => Self::Stopped,
            PlaybackState::Playing => Self::Playing,
            PlaybackState::Paused => Self::Paused,
        }
    }
}
