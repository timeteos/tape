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
    pub artist_index: usize,
    pub artist: Option<ArtistViewModel>,
    pub sections: ArtistSectionViewModel,
}
