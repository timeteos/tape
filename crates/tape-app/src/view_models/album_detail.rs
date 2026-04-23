use crate::{AlbumViewModel, TrackRowViewModel};

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct AlbumDetailViewModel {
    pub album_index: usize,
    pub album: Option<AlbumViewModel>,
    pub tracks: Vec<TrackRowViewModel>,
}
