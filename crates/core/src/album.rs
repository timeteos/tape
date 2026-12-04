use serde::{Deserialize, Serialize};

use crate::{AlbumId, ArtistId, BlobId, SortOrder};

#[derive(Debug, Clone, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub struct Album {
    pub id: AlbumId,
    pub title: String,
    pub artist_id: Option<ArtistId>,
    /// The name `artist_id` is shown with: the album artist, else the artist.
    pub artist: String,
    pub year: Option<i32>,
    pub cover_art: Option<BlobId>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub struct AlbumGroup {
    pub album_id: AlbumId,
    pub title: String,
    pub artist_id: Option<ArtistId>,
    pub artist_name: Option<String>,
    /// Effective artist sort key: explicit names take priority; automatic
    /// names omit their leading article. Empty without an artist.
    pub artist_sort: String,
    pub year: Option<i32>,
    pub cover_art: Option<BlobId>,
    pub track_count: u32,
    pub total_duration_seconds: Option<u32>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum AlbumSort {
    Artist,
    ArtistName,
    Year,
    Title,
}

pub type AlbumSortOrder = SortOrder<AlbumSort>;
