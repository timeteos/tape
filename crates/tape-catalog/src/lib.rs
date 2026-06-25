mod blob_cache;
mod catalog;
mod error;
mod operation_log;
mod projection;
mod query_sql;
mod read_models;
mod replication_state;
pub mod schema;
mod types;
mod util;

use std::future::Future;
use std::path::Path;
use std::pin::Pin;

use tape_core::{BlobId, NodeId, Tag, TagId, TagQuery, Track, TrackFilter, TrackId, TrackQuery};

pub use catalog::{Catalog, CatalogOperationEvent};
pub use error::CatalogError;
pub use types::{
    AddTag, AddTrack, ApplyOutcome, ApplySummary, BlobCacheEntry, BlobCacheStatus, BlobMetadata,
    CatalogConfig, CatalogTrackRow, ImportSummary, KnownDevice, KnownPeer, LibraryInfo,
    LocalDeviceInfo, PeerReplicationState, TagUsage,
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TrackPlaybackView {
    pub track: tape_core::Track,
    pub playable_locally: bool,
}

pub type CatalogFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

pub trait CatalogService: Send + Sync {
    fn node_id(&self) -> &NodeId;

    fn library_info<'a>(&'a self) -> CatalogFuture<'a, Result<LibraryInfo, CatalogError>>;

    fn known_peer<'a>(
        &'a self,
        node_id: &'a NodeId,
    ) -> CatalogFuture<'a, Result<Option<KnownPeer>, CatalogError>>;

    fn known_peers<'a>(&'a self) -> CatalogFuture<'a, Result<Vec<KnownPeer>, CatalogError>>;

    fn upsert_known_peer<'a>(
        &'a self,
        peer: &'a KnownPeer,
    ) -> CatalogFuture<'a, Result<(), CatalogError>>;

    fn tracks<'a>(
        &'a self,
        query: TrackQuery,
    ) -> CatalogFuture<'a, Result<Vec<Track>, CatalogError>>;

    fn count_tracks<'a>(
        &'a self,
        filter: TrackFilter,
    ) -> CatalogFuture<'a, Result<usize, CatalogError>>;

    fn list_tracks<'a>(&'a self) -> CatalogFuture<'a, Result<Vec<Track>, CatalogError>>;

    fn track<'a>(
        &'a self,
        id: &'a TrackId,
    ) -> CatalogFuture<'a, Result<Option<Track>, CatalogError>>;

    fn tag<'a>(&'a self, id: &'a TagId) -> CatalogFuture<'a, Result<Option<Tag>, CatalogError>>;

    fn tag_usage<'a>(
        &'a self,
        query: TagQuery,
    ) -> CatalogFuture<'a, Result<Vec<TagUsage>, CatalogError>>;

    fn add_tag<'a>(&'a self, input: AddTag) -> CatalogFuture<'a, Result<TagId, CatalogError>>;

    fn add_tag_to_track<'a>(
        &'a self,
        track_id: TrackId,
        tag_id: TagId,
    ) -> CatalogFuture<'a, Result<ApplyOutcome, CatalogError>>;

    fn add_tag_to_tracks<'a>(
        &'a self,
        track_ids: Vec<TrackId>,
        tag_id: TagId,
    ) -> CatalogFuture<'a, Result<ApplySummary, CatalogError>>;

    fn remove_tag_from_track<'a>(
        &'a self,
        track_id: TrackId,
        tag_id: TagId,
    ) -> CatalogFuture<'a, Result<ApplyOutcome, CatalogError>>;

    fn rename_tag<'a>(
        &'a self,
        tag_id: TagId,
        new_name: String,
    ) -> CatalogFuture<'a, Result<ApplyOutcome, CatalogError>>;

    fn delete_tag<'a>(
        &'a self,
        tag_id: TagId,
    ) -> CatalogFuture<'a, Result<ApplyOutcome, CatalogError>>;

    fn blob_entry<'a>(
        &'a self,
        blob_id: &'a BlobId,
    ) -> CatalogFuture<'a, Result<Option<BlobCacheEntry>, CatalogError>>;

    fn upsert_blob_entry<'a>(
        &'a self,
        entry: BlobCacheEntry,
    ) -> CatalogFuture<'a, Result<(), CatalogError>>;

    fn reset_downloading_blobs_to_missing<'a>(
        &'a self,
    ) -> CatalogFuture<'a, Result<u64, CatalogError>>;

    fn local_storage_bytes<'a>(&'a self) -> CatalogFuture<'a, Result<u64, CatalogError>>;

    fn ingest_database<'a>(
        &'a self,
        source_path: &'a Path,
    ) -> CatalogFuture<'a, Result<(), CatalogError>>;
}
