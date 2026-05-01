use tape_core::AlbumId;

use crate::{AlbumViewModel, TrackRowViewModel};

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct AlbumDetailViewModel {
    pub album_id: Option<AlbumId>,
    pub album: Option<AlbumViewModel>,
    pub tracks: Vec<TrackRowViewModel>,
}
