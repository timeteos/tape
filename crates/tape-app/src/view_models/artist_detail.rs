use tape_core::ArtistId;

use crate::{AlbumViewModel, ArtistViewModel, TrackRowViewModel};

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ArtistSectionViewModel {
    pub albums: Vec<ArtistAlbumViewModel>,
    pub loose_tracks: Vec<TrackRowViewModel>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ArtistAlbumViewModel {
    pub album: AlbumViewModel,
    pub tracks: Vec<TrackRowViewModel>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ArtistDetailViewModel {
    pub artist_id: Option<ArtistId>,
    pub artist: Option<ArtistViewModel>,
    pub sections: ArtistSectionViewModel,
}
