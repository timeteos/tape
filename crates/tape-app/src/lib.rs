mod app_shell;
mod components;
mod connection;
mod controller;
mod error;
mod library;
mod sync;
mod view_models;

pub use app_shell::{AppShell, AppShellConfig, AppShellServices};
pub use components::{
    AppFuture, AppStorage, BlobDownloadRequest, BlobTransferService, ImportReadyDatabase,
    NativeAppStorage, PlaybackEventStream, PlaybackService, RustBlobTransferService,
    StorageFileMetadata,
};
pub use connection::{
    ConnectionEvent, ConnectionProgress, ConnectionPurpose, ConnectionService,
    PeerConnectionSnapshot, PeerConnectionState, ProgressSink, RustConnectionService,
};
pub use error::AppError;
pub use library::{
    AlbumDownloadStatus, AlbumSortAttribute, LibraryGroupBy, LibraryViewQuery, TrackAvailability,
    TrackSortAttribute,
};
pub use sync::{RustSyncEngine, SyncEngine, SyncEvent, SyncReason};
pub use view_models::*;

#[cfg(test)]
mod tests;
