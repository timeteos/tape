use crate::{
    LibraryInfoViewModel, LibraryViewModel, PlayerViewModel, SearchBarViewModel, TagsViewModel,
    TracklistViewModel,
};

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum StartupState {
    #[default]
    Empty,
    Full(AppViewModel),
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct AppViewModel {
    pub player: Option<PlayerViewModel>,
    pub library: LibraryViewModel,
    pub tracklist: TracklistViewModel,
    pub search: SearchBarViewModel,
    pub tags: TagsViewModel,
    pub library_info: LibraryInfoViewModel,
}
