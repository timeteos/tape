//! The track listing's sort.

use std::ops::Range;

use tape_app::{
    AppCommand, CatalogCommand, CatalogViewModel, FALLBACK_TRACK_SORT, TrackSortAttribute,
    TrackSortSpec,
};

use super::TapeRoot;

/// The lists hold every row: they draw only the visible ones.
pub(crate) const ALL: Range<usize> = 0..usize::MAX;

impl TapeRoot {
    pub(crate) fn update_sort(&mut self, attribute: TrackSortAttribute) {
        let sort = match &self.catalog_view {
            CatalogViewModel::Tracks(tracks) => tracks.sort,
            _ => FALLBACK_TRACK_SORT,
        };
        self.dispatch(AppCommand::Catalog(CatalogCommand::ShowTracks {
            sort: prepend_track_sort(attribute, sort),
            range: ALL,
        }));
    }
}

fn prepend_track_sort(attribute: TrackSortAttribute, sort: TrackSortSpec) -> TrackSortSpec {
    [attribute, sort[0], sort[1], sort[2]]
}
