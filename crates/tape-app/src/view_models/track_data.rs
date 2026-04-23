use std::ops::Range;

use crate::{TrackRowViewModel, TrackSortAttribute};

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct TrackData {
    pub total_count: usize,
    pub visible_range: Range<usize>,
    pub rows: Vec<TrackRowViewModel>,
    pub sort_attribute: TrackSortAttribute,
    pub sort_ascending: bool,
}
