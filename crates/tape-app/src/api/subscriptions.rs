use tokio::sync::watch;

use crate::{
    LibraryInfoViewModel, LibraryViewModel, PlayerViewModel, ReplicationViewModel,
    SearchBarViewModel, StatusViewModel, TagsViewModel, TracklistViewModel,
};

#[derive(Clone)]
pub struct AppSubscriptions {
    pub player: watch::Receiver<Option<PlayerViewModel>>,
    pub library: watch::Receiver<LibraryViewModel>,
    pub tracklist: watch::Receiver<TracklistViewModel>,
    pub search: watch::Receiver<SearchBarViewModel>,
    pub tags: watch::Receiver<TagsViewModel>,
    pub status: watch::Receiver<StatusViewModel>,
    pub replication: watch::Receiver<ReplicationViewModel>,
    pub library_info: watch::Receiver<LibraryInfoViewModel>,
}
