use std::ops::Range;

use crate::TracklistEntryViewModel;

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct TracklistViewModel {
    pub total_count: usize,
    pub visible_range: Range<usize>,
    pub rows: Vec<TracklistEntryViewModel>,
}
