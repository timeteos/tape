//! The track listing's sort.

use tape_app::{AppCommand, CatalogCommand, TrackSortAttribute};

use super::TapeRoot;

impl TapeRoot {
    pub(crate) fn update_sort(&mut self, attribute: TrackSortAttribute) {
        self.dispatch(AppCommand::Catalog(CatalogCommand::SetTrackSort(attribute)));
    }
}
