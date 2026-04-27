use tape_core::{TagId, TrackId};

use crate::TrackAvailability;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TrackRowViewModel {
    pub id: TrackId,
    pub title: String,
    pub album: String,
    pub artist: String,
    pub duration_label: String,
    pub disc_number: Option<u32>,
    pub track_number: Option<u32>,
    pub availability: TrackAvailability,
    pub tags: Vec<TagId>,
    pub is_selected: bool,
    pub is_current: bool,
}
