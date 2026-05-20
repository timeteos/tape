pub mod api;
mod app;
mod controllers;
mod error;
mod library;
mod runtime;
mod view_models;

pub use api::{AppCommand, SetupCommand};
pub use app::{TapeApp, TapeAppConfig};
pub use error::AppError;
pub use library::{
    AlbumDownloadStatus, AlbumSortAttribute, LibraryGroupBy, LibraryViewQuery, TrackAvailability,
    TrackSortAttribute,
};
pub use tape_core::PeerId;
pub use view_models::*;

#[cfg(test)]
mod tests;
