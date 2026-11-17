//! The track listing's sort, and the tag selection of the listing shown.

use tape_app::{AppCommand, CatalogCommand, CatalogViewModel, SortBy, TrackSortKey};

use super::TapeRoot;

impl TapeRoot {
    pub(crate) fn update_sort(&mut self, sort: SortBy<TrackSortKey>) {
        self.dispatch(AppCommand::Catalog(CatalogCommand::SetTrackSort(sort)));
    }

    /// The tag selection of the listing shown, as its view says: the title
    /// and the rows change together. `tags_view` has it before the rows
    /// arrive; under a page, which names no selection, it is the one to read.
    pub(crate) fn listed_tags(&self) -> Option<&[tape_core::TagId]> {
        let filter = match &self.catalog_view {
            CatalogViewModel::Tracks(data) => &data.filter,
            CatalogViewModel::Albums(data) => &data.filter,
            CatalogViewModel::Artists(data) => &data.filter,
            CatalogViewModel::Album(_) | CatalogViewModel::Artist(_) => {
                return self.tags_view.selected_tags.as_deref();
            }
        };
        filter.tags.as_deref()
    }
}
