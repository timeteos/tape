use crate::{
    LibraryViewModel, PlayerViewModel, SearchBarViewModel, StatusViewModel, TagsViewModel,
    TracklistViewModel,
};

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct AppViewModel {
    pub player: Option<PlayerViewModel>,
    pub library: LibraryViewModel,
    pub tracklist: TracklistViewModel,
    pub search: SearchBarViewModel,
    pub tags: TagsViewModel,
    pub status: StatusViewModel,
}
