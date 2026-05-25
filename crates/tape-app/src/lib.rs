mod app;
mod commands;
mod controllers;
mod error;
mod file_transfer;
mod library_storage;
mod managers;
mod runtime;
mod setup;
mod tape;
mod view_models;

pub use app::AppView;
pub use commands::{AppCommand, CatalogFilter, CatalogQuery, SetupCommand};
pub use error::{AppError, AppResult};
pub use file_transfer::{
    FileTransferEvent, FileTransferEventStream, FileTransferFuture, FileTransferId,
    FileTransferKind, FileTransferPayload, FileTransferPeer, FileTransferRequest,
    FileTransferService, FileTransferSnapshot, FileTransferState,
};
pub use library_storage::{
    ArtworkImageFormat, ArtworkThumbnailSpec, LibraryStorageFuture, LibraryStorageService,
};
pub use managers::{
    CreateLibraryInput, DownloadEvent, DownloadJobId, DownloadJobSnapshot, DownloadJobState,
    DownloadManager, Library, LibraryImportSummary, LibraryInfo, PeerSyncSnapshot, SyncEvent,
    SyncJobId, SyncJobState, SyncManager, SyncReason,
};
pub use runtime::{CommandSender, CommandView, ViewNode};
pub use setup::SetupView;
pub use tape::{AudioBackendFactory, StateView, TapeApp, TapeAppConfig, TapeAppServices, TapeMode};
pub use view_models::*;
