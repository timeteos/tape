pub mod commands;
pub mod dto;
#[cfg(target_os = "android")]
pub mod playback;

#[cfg(target_os = "android")]
mod android;

use std::num::TryFromIntError;

pub use commands::MobileBridge;
pub use dto::{AppDto, StartupStateDto};
use tape_app::{AppError, TapeApp, TapeAppConfig};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MobileBridgeError {
    message: String,
}

impl MobileBridgeError {
    pub fn new(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
        }
    }

    pub fn message(&self) -> &str {
        &self.message
    }
}

impl std::fmt::Display for MobileBridgeError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for MobileBridgeError {}

impl From<AppError> for MobileBridgeError {
    fn from(value: AppError) -> Self {
        Self::new(value.message)
    }
}

impl From<TryFromIntError> for MobileBridgeError {
    fn from(value: TryFromIntError) -> Self {
        Self::new(format!("integer conversion failed: {value}"))
    }
}

pub type MobileBridgeResult<T> = Result<T, MobileBridgeError>;

pub fn open_android_app_shell(
    config: TapeAppConfig,
    cache_root: impl Into<std::path::PathBuf>,
) -> MobileBridgeResult<MobileBridge> {
    let cache_root = cache_root.into();
    let database_staging_dir = config
        .db_path
        .parent()
        .map(|parent| parent.join("database-imports"))
        .unwrap_or_else(|| cache_root.join("database-imports"));
    let config = config
        .with_artwork_cache_dir(cache_root.join("artwork"))
        .with_database_staging_dir(database_staging_dir);
    #[cfg(target_os = "android")]
    let app = TapeApp::open_with_audio_backend(config, playback::AndroidMedia3AudioBackend::new())?;
    #[cfg(not(target_os = "android"))]
    let app =
        TapeApp::open_with_audio_backend(config, tape_playback::DummyAudioBackend::default())?;
    Ok(MobileBridge::new(app))
}
