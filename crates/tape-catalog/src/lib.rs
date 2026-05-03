mod blob_cache;
mod catalog;
mod error;
mod migration;
mod operation_log;
mod projection;
mod query_sql;
mod read_models;
mod replication_state;
mod types;
mod util;

pub use catalog::{Catalog, CatalogOperationEvent};
pub use error::CatalogError;
pub use types::{
    AddTag, AddTrack, ApplyOutcome, ApplySummary, BlobCacheEntry, BlobCacheStatus, CatalogConfig,
    ImportSummary, KnownDevice, KnownPeer, LibraryInfo, LocalDeviceInfo, PeerReplicationState,
    TagUsage,
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TrackPlaybackView {
    pub track: tape_core::Track,
    pub playable_locally: bool,
}
