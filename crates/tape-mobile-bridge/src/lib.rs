pub mod commands;
pub mod dto;
#[cfg(target_os = "android")]
pub mod playback;
pub mod storage;

#[cfg(target_os = "android")]
mod android;

use std::num::TryFromIntError;

pub use commands::MobileBridge;
pub use dto::AppDto;
pub use storage::AndroidAppStorage;
use tape_app::{AppError, AppShell, AppShellConfig, AppShellServices, RustConnectionService};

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
    config: AppShellConfig,
    cache_root: impl Into<std::path::PathBuf>,
) -> MobileBridgeResult<MobileBridge> {
    let cache_root = cache_root.into();
    Ok(MobileBridge::new(AppShell::open(
        config.clone(),
        |catalog| {
            #[cfg(target_os = "android")]
            let playback = std::sync::Arc::new(tape_playback::PlaybackService::with_backend(
                catalog,
                playback::AndroidMedia3AudioBackend::new(),
            ));
            #[cfg(not(target_os = "android"))]
            let playback = std::sync::Arc::new(tape_playback::PlaybackService::with_backend(
                catalog,
                tape_playback::DummyAudioBackend::default(),
            ));
            let storage = std::sync::Arc::new(AndroidAppStorage::new(
                config.db_path.clone(),
                config.files_path.clone(),
                cache_root,
            ));
            let connection = std::sync::Arc::new(RustConnectionService::with_identity(
                config.device_id.0.clone(),
                config.device_id.clone(),
                config.device_name.clone(),
            )?);
            Ok(AppShellServices::new(playback, storage, connection))
        },
    )?))
}
