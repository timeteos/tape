use tape_core::TrackId;

use crate::{
    AlbumData, AlbumDetailViewModel, ArtistData, ArtistDetailViewModel, EmptyLibraryViewModel,
    LibraryErrorViewModel, LibraryHeaderViewModel, TrackData,
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LibraryData {
    Empty(EmptyLibraryViewModel),
    Error(LibraryErrorViewModel),
    Track(TrackData),
    Album(AlbumData),
    AlbumDetail(AlbumDetailViewModel),
    Artist(ArtistData),
    ArtistDetail(ArtistDetailViewModel),
}

impl Default for LibraryData {
    fn default() -> Self {
        Self::Empty(EmptyLibraryViewModel)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct LibraryViewModel {
    pub header: LibraryHeaderViewModel,
    pub selected_track_id: Option<TrackId>,
    pub data: LibraryData,
}
