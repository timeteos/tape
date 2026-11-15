//! The track listing's sort.

use std::ops::Range;

use tape_app::{AppCommand, CatalogCommand, TrackSortAttribute};

use super::TapeRoot;

/// The lists hold every row: they draw only the visible ones.
pub(crate) const ALL: Range<usize> = 0..usize::MAX;

impl TapeRoot {
    pub(crate) fn update_sort(&mut self, attribute: TrackSortAttribute) {
        self.dispatch(AppCommand::Catalog(CatalogCommand::SetTrackSort(attribute)));
    }
}
