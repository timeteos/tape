use std::ops::Range;

use crate::{AlbumSortAttribute, AlbumViewModel};

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct AlbumData {
    pub total_count: usize,
    pub visible_range: Range<usize>,
    pub rows: Vec<AlbumViewModel>,
    pub sort_attribute: AlbumSortAttribute,
    pub sort_ascending: bool,
}
