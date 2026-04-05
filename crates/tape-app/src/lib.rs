use std::fmt;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use tape_catalog::{CatalogEngine, CatalogError};
use tape_core::{DeviceId, Track, TrackId};
use tape_playback::{PlaybackError, PlaybackService, PlaybackSnapshot, PlaybackStatus};
use tape_store::{BlobStore, LibsqlStore, LibsqlStoreConfig, StoreError};
use tokio::runtime::{Builder, Runtime};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppShellConfig {
    pub device_id: DeviceId,
    pub db_path: PathBuf,
}

impl AppShellConfig {
    pub fn new(device_id: impl Into<DeviceId>, db_path: impl Into<PathBuf>) -> Self {
        Self {
            device_id: device_id.into(),
            db_path: db_path.into(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppError {
    pub message: String,
}

impl AppError {
    pub fn new(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
        }
    }
}

impl fmt::Display for AppError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for AppError {}

pub struct AppShell {
    config: AppShellConfig,
    runtime: Runtime,
    catalog: Arc<CatalogEngine<LibsqlStore>>,
    playback: Arc<PlaybackService<CatalogEngine<LibsqlStore>>>,
}

impl AppShell {
    pub fn open(config: AppShellConfig) -> Result<Self, AppError> {
        let runtime = Builder::new_multi_thread()
            .enable_all()
            .build()
            .map_err(|error| AppError::new(format!("failed to build tokio runtime: {error}")))?;

        let store = runtime.block_on(LibsqlStore::open(LibsqlStoreConfig::Local {
            path: config.db_path.clone(),
        }))?;
        let catalog = Arc::new(CatalogEngine::new(config.device_id.clone(), store));
        let playback = Arc::new(PlaybackService::new(catalog.clone()).map_err(AppError::from)?);

        Ok(Self {
            config,
            runtime,
            catalog,
            playback,
        })
    }

    pub fn summary(&self) -> &'static str {
        "single-process shell embedding UI, player, catalog node and replication"
    }

    pub fn device_id(&self) -> &DeviceId {
        &self.config.device_id
    }

    pub fn db_path(&self) -> &Path {
        &self.config.db_path
    }

    pub fn list_tracks(&self) -> Result<Vec<Track>, AppError> {
        self.runtime
            .block_on(self.catalog.list_tracks())
            .map_err(AppError::from)
    }

    pub fn search_tracks(&self, query: &str) -> Result<Vec<Track>, AppError> {
        self.runtime
            .block_on(self.catalog.search_tracks(query))
            .map_err(AppError::from)
    }

    pub fn playback_snapshot(&self) -> Result<PlaybackSnapshot, AppError> {
        self.runtime
            .block_on(self.playback.snapshot())
            .map_err(AppError::from)
    }

    pub fn play_track(&self, track_id: &TrackId) -> Result<PlaybackSnapshot, AppError> {
        self.runtime
            .block_on(self.playback.play_track(track_id.clone()))
            .map_err(AppError::from)
    }

    pub fn toggle_playback(
        &self,
        preferred_track_id: Option<&TrackId>,
    ) -> Result<PlaybackSnapshot, AppError> {
        let snapshot = self.playback_snapshot()?;

        match snapshot.status {
            PlaybackStatus::Playing => self
                .runtime
                .block_on(self.playback.pause())
                .map_err(AppError::from),
            PlaybackStatus::Paused => self
                .runtime
                .block_on(self.playback.play())
                .map_err(AppError::from),
            PlaybackStatus::Stopped => {
                let track_id = preferred_track_id
                    .cloned()
                    .or(snapshot.selected_track_id)
                    .ok_or_else(|| {
                        AppError::new("cannot start playback without a selected track")
                    })?;

                self.runtime
                    .block_on(self.playback.play_track(track_id))
                    .map_err(AppError::from)
            }
        }
    }

    pub fn seek_playback(&self, position_ms: u64) -> Result<PlaybackSnapshot, AppError> {
        self.runtime
            .block_on(self.playback.seek(position_ms))
            .map_err(AppError::from)
    }

    pub fn skip_playback(&self) -> Result<PlaybackSnapshot, AppError> {
        self.runtime
            .block_on(self.playback.skip())
            .map_err(AppError::from)
    }

    pub fn restart_current_track(&self) -> Result<PlaybackSnapshot, AppError> {
        self.seek_playback(0)
    }

    pub fn artwork_path_for_track(&self, track_id: &TrackId) -> Result<Option<PathBuf>, AppError> {
        self.runtime
            .block_on(async {
                let Some(track) = self.catalog.track(track_id).await? else {
                    return Ok::<Option<PathBuf>, AppError>(None);
                };

                let Some(blob_id) = track.cover_art else {
                    return Ok::<Option<PathBuf>, AppError>(None);
                };

                Ok(self
                    .catalog
                    .store()
                    .read_blob_entry(&blob_id)
                    .await?
                    .and_then(|entry| entry.local_path))
            })
            .map_err(AppError::from)
    }
}

impl From<StoreError> for AppError {
    fn from(error: StoreError) -> Self {
        Self::new(error.message)
    }
}

impl From<CatalogError> for AppError {
    fn from(error: CatalogError) -> Self {
        Self::new(format!("{error:?}"))
    }
}

impl From<PlaybackError> for AppError {
    fn from(error: PlaybackError) -> Self {
        Self::new(error.message)
    }
}
