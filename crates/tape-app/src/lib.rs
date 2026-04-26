mod app_shell;
mod controller;
mod error;
mod library;
mod view_models;

pub use app_shell::{AppShell, AppShellConfig};
pub use error::AppError;
pub use library::{
    AlbumDownloadStatus, AlbumSortAttribute, LibraryGroupBy, LibraryViewQuery, TrackAvailability,
    TrackSortAttribute,
};
pub use view_models::*;

#[cfg(test)]
mod tests;
