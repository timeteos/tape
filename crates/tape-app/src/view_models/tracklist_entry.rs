use tape_core::TrackId;
use tape_core::tracklist::TrackListPosition;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TracklistEntryKind {
    Current,
    History,
    Manual,
    Generated,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TracklistEntryViewModel {
    pub id: TrackId,
    pub title: String,
    pub artist: String,
    pub kind: TracklistEntryKind,
    pub position: Option<TrackListPosition>,
}

impl TracklistEntryViewModel {
    pub fn is_current(&self) -> bool {
        self.kind == TracklistEntryKind::Current
    }
}
