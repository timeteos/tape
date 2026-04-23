use tape_core::TrackId;

use crate::{AlbumData, AlbumDetailViewModel, ArtistData, LibraryHeaderViewModel, TrackData};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LibraryData {
    Track(TrackData),
    Album(AlbumData),
    AlbumDetail(AlbumDetailViewModel),
    Artist(ArtistData),
}

impl Default for LibraryData {
    fn default() -> Self {
        Self::Track(TrackData::default())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct LibraryViewModel {
    pub header: LibraryHeaderViewModel,
    pub selected_track_id: Option<TrackId>,
    pub data: LibraryData,
}
