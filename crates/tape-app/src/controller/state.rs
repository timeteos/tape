use std::collections::BTreeMap;
use std::ops::Range;
use std::path::PathBuf;

use tape_core::{AlbumId, ArtistId, TrackId};
use tape_playback::PlaybackSnapshot;
use tape_replication::PairedPeer;

use crate::{
    AlbumSortAttribute, AlbumViewModel, ArtistViewModel, LibraryViewQuery, PeerId,
    ReplicationViewModel, TagViewModel, TrackRowViewModel, TrackSortAttribute,
    TracklistEntryViewModel,
};
use tape_core::Track;

use super::tracklist::{AppTrackList, TrackKey};

// Number of rows copied into derived tracklist previews such as queue/view snapshots.
// Lower values reduce preview work but make those summaries shorter; this does not
// control library scrolling.
pub(crate) const TRACKLIST_PREVIEW_LEN: usize = 64;
pub(crate) const PREVIOUS_TRACK_THRESHOLD_MS: u64 = 2_000;

// Number of library track rows fetched from the catalog and kept in the app buffer.
// Higher values reduce catalog round-trips while scrolling, at the cost of more row
// view-model construction and memory. Lower values are useful for stress-testing
// window boundaries, but can make fast scrolling hit the catalog more often. When
// this is smaller than the publish window, the actual fetch is raised to cover the
// publish window, so values below LIBRARY_TRACK_PUBLISH_LEN have no caching benefit.
pub(crate) const LIBRARY_TRACK_BUFFER_LEN: usize = 1024;

// Minimum number of library track rows published to the UI in TrackData.rows.
// The app may publish more when the UI's requested viewport is larger than this.
// Higher values reduce UI/app request churn; lower values reduce per-publish cloning
// and make boundary bugs easier to reproduce during testing.
pub(crate) const LIBRARY_TRACK_PUBLISH_LEN: usize = 128;

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub(crate) struct TrackRowBuffer {
    pub(crate) total_count: usize,
    pub(crate) loaded_range: Range<usize>,
    pub(crate) rows: Vec<TrackRowViewModel>,
}

#[derive(Debug, Default)]
pub(crate) struct ProjectionState {
    pub(crate) library_query: LibraryViewQuery,
    pub(crate) selected_track_id: Option<TrackId>,
    pub(crate) library_tracks: Vec<Track>,
    pub(crate) library_rows: Vec<TrackRowViewModel>,
    pub(crate) library_track_buffer: TrackRowBuffer,
    pub(crate) requested_track_range: Range<usize>,
    pub(crate) tag_rows: Vec<TagViewModel>,
    pub(crate) album_rows: Vec<AlbumViewModel>,
    pub(crate) artist_rows: Vec<ArtistViewModel>,
    pub(crate) album_sort_attribute: AlbumSortAttribute,
    pub(crate) album_sort_ascending: bool,
    pub(crate) selected_album_id: Option<AlbumId>,
    pub(crate) selected_artist_id: Option<ArtistId>,
    pub(crate) track_catalog: Vec<TrackMetadata>,
    pub(crate) track_keys_by_id: BTreeMap<TrackId, TrackKey>,
    pub(crate) tracklist: Option<AppTrackList>,
    pub(crate) tracklist_preview_start: usize,
    pub(crate) tracklist_preview: Vec<TracklistEntryViewModel>,
    pub(crate) playback_snapshot: PlaybackSnapshot,
    pub(crate) artwork_path: Option<PathBuf>,
    pub(crate) last_error: Option<String>,
    pub(crate) replication: ReplicationViewModel,
    pub(crate) paired_peers: BTreeMap<PeerId, PairedPeer>,
    pub(crate) library_local_storage_bytes: u64,
    pub(crate) is_main_node: bool,
}

impl ProjectionState {
    pub(crate) fn new() -> Self {
        Self {
            library_query: LibraryViewQuery {
                sort_attribute: TrackSortAttribute::Artist,
                sort_ascending: true,
                ..LibraryViewQuery::default()
            },
            album_sort_attribute: AlbumSortAttribute::Artist,
            album_sort_ascending: true,
            is_main_node: true,
            ..Self::default()
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct TrackMetadata {
    pub(crate) id: TrackId,
    pub(crate) title: String,
    pub(crate) artist: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) struct DirtyViews {
    pub(crate) player: bool,
    pub(crate) library: bool,
    pub(crate) tracklist: bool,
    pub(crate) search: bool,
    pub(crate) tags: bool,
    pub(crate) status: bool,
    pub(crate) replication: bool,
    pub(crate) library_info: bool,
}

impl DirtyViews {
    pub(crate) fn all() -> Self {
        Self {
            player: true,
            library: true,
            tracklist: true,
            search: true,
            tags: true,
            status: true,
            replication: true,
            library_info: true,
        }
    }

    pub(crate) fn player() -> Self {
        Self {
            player: true,
            ..Self::default()
        }
    }

    pub(crate) fn library() -> Self {
        Self {
            library: true,
            ..Self::default()
        }
    }

    pub(crate) fn tracklist() -> Self {
        Self {
            tracklist: true,
            ..Self::default()
        }
    }

    pub(crate) fn status() -> Self {
        Self {
            status: true,
            ..Self::default()
        }
    }

    pub(crate) fn replication() -> Self {
        Self {
            replication: true,
            ..Self::default()
        }
    }

    pub(crate) fn with_library(mut self) -> Self {
        self.library = true;
        self
    }

    pub(crate) fn with_tracklist(mut self) -> Self {
        self.tracklist = true;
        self
    }

    pub(crate) fn with_search(mut self) -> Self {
        self.search = true;
        self
    }

    pub(crate) fn with_status(mut self) -> Self {
        self.status = true;
        self
    }

    pub(crate) fn with_tags(mut self) -> Self {
        self.tags = true;
        self
    }

    pub(crate) fn with_library_info(mut self) -> Self {
        self.library_info = true;
        self
    }
}
