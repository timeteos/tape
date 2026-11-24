//! The track listing's sort, and the tag selection of the listing shown.

use tape_app::{AppCommand, CatalogCommand};
use tape_core::TrackSortOrder;

use super::TapeRoot;

impl TapeRoot {
    pub(crate) fn update_sort(&mut self, sort: TrackSortOrder) {
        if let Some(listing) = self.catalog_view.listing() {
            self.dispatch(AppCommand::Catalog(CatalogCommand::SetTrackSort {
                view: listing.place.request.clone(),
                first: sort,
            }));
        }
    }

    /// The tag selection of the listing shown, as its view says: the title
    /// and the rows change together. `tags_view` has it before the rows
    /// arrive; under a page, which names no selection, it is the one to read.
    pub(crate) fn listed_tags(&self) -> Option<&[tape_core::TagId]> {
        match self.catalog_view.listing() {
            Some(listing) => listing.place.request.selected_tags(),
            None => self.tags_view.request.request.selected_tags(),
        }
    }
}
