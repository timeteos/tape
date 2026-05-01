use std::future::Future;
use std::path::PathBuf;
use std::pin::Pin;
use std::sync::Arc;

use tape_catalog::Catalog;
use tape_core::TrackId;
use tape_playback::{PlaybackEvent, PlaybackSnapshot};
use tape_replication::{BlobDownloadSummary, PairedPeer, ReplicationManager};
use tokio::sync::broadcast;

use crate::AppError;

pub type AppFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;
pub type PlaybackEventStream = broadcast::Receiver<PlaybackEvent>;

pub trait PlaybackService: Send + Sync {
    fn play_track<'a>(
        &'a self,
        track_id: TrackId,
    ) -> AppFuture<'a, Result<PlaybackSnapshot, AppError>>;

    fn play<'a>(&'a self) -> AppFuture<'a, Result<PlaybackSnapshot, AppError>>;

    fn pause<'a>(&'a self) -> AppFuture<'a, Result<PlaybackSnapshot, AppError>>;

    fn seek<'a>(&'a self, position_ms: u64) -> AppFuture<'a, Result<PlaybackSnapshot, AppError>>;

    fn stop<'a>(&'a self) -> AppFuture<'a, Result<PlaybackSnapshot, AppError>>;

    fn skip<'a>(&'a self) -> AppFuture<'a, Result<PlaybackSnapshot, AppError>>;

    fn snapshot<'a>(&'a self) -> AppFuture<'a, Result<PlaybackSnapshot, AppError>>;

    fn subscribe(&self) -> PlaybackEventStream;
}

impl PlaybackService for tape_playback::PlaybackService<Catalog> {
    fn play_track<'a>(
        &'a self,
        track_id: TrackId,
    ) -> AppFuture<'a, Result<PlaybackSnapshot, AppError>> {
        Box::pin(async move {
            tape_playback::PlaybackService::play_track(self, track_id)
                .await
                .map_err(AppError::from)
        })
    }

    fn play<'a>(&'a self) -> AppFuture<'a, Result<PlaybackSnapshot, AppError>> {
        Box::pin(async move {
            tape_playback::PlaybackService::play(self)
                .await
                .map_err(AppError::from)
        })
    }

    fn pause<'a>(&'a self) -> AppFuture<'a, Result<PlaybackSnapshot, AppError>> {
        Box::pin(async move {
            tape_playback::PlaybackService::pause(self)
                .await
                .map_err(AppError::from)
        })
    }

    fn seek<'a>(&'a self, position_ms: u64) -> AppFuture<'a, Result<PlaybackSnapshot, AppError>> {
        Box::pin(async move {
            tape_playback::PlaybackService::seek(self, position_ms)
                .await
                .map_err(AppError::from)
        })
    }

    fn stop<'a>(&'a self) -> AppFuture<'a, Result<PlaybackSnapshot, AppError>> {
        Box::pin(async move {
            tape_playback::PlaybackService::stop(self)
                .await
                .map_err(AppError::from)
        })
    }

    fn skip<'a>(&'a self) -> AppFuture<'a, Result<PlaybackSnapshot, AppError>> {
        Box::pin(async move {
            tape_playback::PlaybackService::skip(self)
                .await
                .map_err(AppError::from)
        })
    }

    fn snapshot<'a>(&'a self) -> AppFuture<'a, Result<PlaybackSnapshot, AppError>> {
        Box::pin(async move {
            tape_playback::PlaybackService::snapshot(self)
                .await
                .map_err(AppError::from)
        })
    }

    fn subscribe(&self) -> PlaybackEventStream {
        self.subscribe_events()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BlobDownloadRequest {
    pub peer: PairedPeer,
    pub track_ids: Vec<TrackId>,
    pub blob_root: PathBuf,
}

pub trait BlobTransferService: Send + Sync {
    fn request_download<'a>(
        &'a self,
        request: BlobDownloadRequest,
    ) -> AppFuture<'a, Result<BlobDownloadSummary, AppError>>;

    fn cancel_download<'a>(&'a self, operation_id: String) -> AppFuture<'a, Result<(), AppError>>;
}

pub struct RustBlobTransferService {
    catalog: Arc<Catalog>,
    replication: Arc<ReplicationManager>,
}

impl RustBlobTransferService {
    pub fn new(catalog: Arc<Catalog>, replication: Arc<ReplicationManager>) -> Self {
        Self {
            catalog,
            replication,
        }
    }
}

impl BlobTransferService for RustBlobTransferService {
    fn request_download<'a>(
        &'a self,
        request: BlobDownloadRequest,
    ) -> AppFuture<'a, Result<BlobDownloadSummary, AppError>> {
        Box::pin(async move {
            self.replication
                .download_tracks(
                    &self.catalog,
                    &request.peer,
                    request.track_ids,
                    &request.blob_root,
                )
                .await
                .map_err(AppError::from)
        })
    }

    fn cancel_download<'a>(&'a self, operation_id: String) -> AppFuture<'a, Result<(), AppError>> {
        Box::pin(async move {
            Err(AppError::new(format!(
                "download operation {operation_id} cannot be cancelled by the Rust blob transfer service yet"
            )))
        })
    }
}
