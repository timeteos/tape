mod commands;
mod controllers;
mod device_name;
mod downloads;
mod error;
mod file_cleanup;
mod file_reports;
mod importer;
mod imports;
mod library_storage;
mod listens;
mod managers;
mod modes;
mod notifications;
mod playback_source;
mod player;
mod projection;
mod replication;
mod runtime;
mod sync;
mod tape;
#[cfg(test)]
mod tests;
mod view_models;

pub use commands::{AppCommand, CatalogFilter, CatalogQuery, DownloadScope, SetupCommand};
pub use error::{AppError, AppResult};
pub use importer::{ImportError, Importer, Prepared, PreparedFile, Source};
pub use library_storage::{
    ArtworkImageFormat, ArtworkThumbnailSpec, LibraryStorageFuture, LibraryStorageService,
};
pub use managers::{CreateLibraryInput, Library, LibraryInfo};
pub use modes::app::AppView;
pub use modes::setup::SetupView;
pub use replication::CatalogLog;
pub use runtime::{CommandSender, CommandView, ViewNode};
pub use tape::{
    PlayerFactory, Session, StateView, TapeApp, TapeAppConfig, TapeAppServices, TapeMode,
};
pub use view_models::*;

pub use tape_device_name::{DeviceNameProvider, SystemDeviceName};

pub use notifications::NotificationPreferences;
pub use tape_notifications::{Notifications, Permission as NotificationPermission};
