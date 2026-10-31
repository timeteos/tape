mod blob_cache;
mod catalog;
mod error;
mod operation_log;
mod projection;
mod query_sql;
mod read_models;
pub mod schema;
mod types;
mod util;

pub use catalog::{Catalog, CatalogOperationEvent};
pub use error::CatalogError;
pub use types::{
    AddTag, AddTrack, ApplyOutcome, ApplySummary, BlobCacheEntry, BlobCacheStatus, CatalogConfig,
    CatalogTrackRow, LibraryInfo, LocalDeviceInfo, TagUsage,
};
