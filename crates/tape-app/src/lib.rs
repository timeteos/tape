mod commands;
mod controllers;
mod error;
mod file_transfer;
mod library_storage;
mod managers;
mod modes;
mod runtime;
mod tape;
mod view_models;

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
pub use modes::app::AppView;
pub use modes::setup::SetupView;
pub use runtime::{CommandSender, CommandView, ViewNode};
pub use tape::{AudioBackendFactory, StateView, TapeApp, TapeAppConfig, TapeAppServices, TapeMode};
pub use view_models::*;
