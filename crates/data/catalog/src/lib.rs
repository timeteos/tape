//! One library on this device: its operation log and the SQL tables
//! projected from it (ADR 0001).

mod catalog;
mod duels;
pub use duels::{DuelHistory, Ranking, RatedTrack};
mod error;
mod files;
mod grouping;
mod log;
mod projection;
mod query_sql;
mod readers;
pub mod schema;
mod search;
mod stats;
pub use stats::*;
mod types;
mod util;

pub use catalog::{
    Catalog, CatalogCommit, RailSample, RailSampling, ReportedAvailability, TrackIdRows,
};
pub use error::CatalogError;
pub use search::words as normalize_words;
pub use types::{
    ArtistImages, CatalogConfig, CatalogTrackRow, CollectionFiles, CollectionKind, Device,
    DownloadChanges, EditResult, FileRole, FoundAlbum, FoundArtist, FoundTrack, LibraryInfo,
    ListingTotals, NeededFile, RemovalCounts, SearchItem, SearchResult, SortValue,
    StoredCollection, Tag, Track, TrackEdit, artist_links,
};
