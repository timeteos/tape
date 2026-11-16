use serde::{Deserialize, Serialize};

use crate::{AlbumId, ArtistId, BlobId};

#[derive(Debug, Clone, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub struct Album {
    pub id: AlbumId,
    pub title: String,
    pub artist_id: Option<ArtistId>,
    pub year: Option<i32>,
    pub cover_art: Option<BlobId>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub struct AlbumGroup {
    pub album_id: AlbumId,
    pub title: String,
    pub artist_id: Option<ArtistId>,
    pub artist_name: Option<String>,
    pub year: Option<i32>,
    pub cover_art: Option<BlobId>,
    pub track_count: u32,
    pub total_duration_seconds: Option<u32>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum AlbumSort {
    Artist,
    Year,
    Title,
    RecentlyAdded,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct AlbumSortOrder {
    pub sort: AlbumSort,
    pub ascending: bool,
}

impl AlbumSortOrder {
    pub fn new(sort: AlbumSort, ascending: bool) -> Self {
        Self { sort, ascending }
    }
}
