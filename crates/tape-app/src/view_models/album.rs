use std::path::PathBuf;

use tape_core::{AlbumId, TrackId};

use crate::AlbumDownloadStatus;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AlbumViewModel {
    pub album_id: Option<AlbumId>,
    pub album_title: String,
    pub artist_name: String,
    pub artwork_path: Option<PathBuf>,
    pub track_count: usize,
    pub track_ids: Vec<TrackId>,
    pub download_status: AlbumDownloadStatus,
}
