use std::ops::Range;

use crate::ArtistViewModel;

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ArtistData {
    pub total_count: usize,
    pub visible_range: Range<usize>,
    pub rows: Vec<ArtistViewModel>,
}
