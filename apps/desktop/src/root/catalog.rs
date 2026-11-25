//! The track listing's sort, and the tag selection of the listing shown.

use tape_app::{AppCommand, CatalogCommand, CatalogVersion};
use tape_core::TrackSortOrder;

use super::TapeRoot;

impl TapeRoot {
    pub(crate) fn update_sort(&mut self, version: CatalogVersion, sort: TrackSortOrder) {
        self.dispatch(AppCommand::Catalog(CatalogCommand::SortTracks {
            version,
            first: sort,
        }));
    }

    /// The tag selection of the listing shown, as its view says: the title
    /// and the rows change together. `tags_view` has it before the rows
    /// arrive; under a page, which names no selection, it is the one to read.
    pub(crate) fn listed_tags(&self) -> Option<&[tape_core::TagId]> {
        match self.catalog_view.listing() {
            Some(listing) => listing.request.selected_tags(),
            None => self.tags_view.request.selected_tags(),
        }
    }
}
