//! The catalog query: sort, grouping, and showing an album or an artist.

use std::ops::Range;

use tape_app::{
    AppCommand, CatalogFilter, CatalogGroupSort, CatalogQuery, CatalogViewModel,
    DEFAULT_ALBUM_SORT, FALLBACK_TRACK_SORT, TrackSortAttribute, TrackSortSpec,
};

use super::TapeRoot;

/// The lists hold every row: they draw only the visible ones.
const ALL: Range<usize> = 0..usize::MAX;

impl TapeRoot {
    pub(crate) fn update_sort(&mut self, attribute: TrackSortAttribute) {
        let sort = match &self.catalog_view {
            CatalogViewModel::Tracks(tracks) => {
                [attribute, tracks.sort[0], tracks.sort[1], tracks.sort[2]]
            }
            _ => prepend_track_sort(attribute, FALLBACK_TRACK_SORT),
        };
        self.set_catalog_query(CatalogGroupSort::Track(sort));
    }

    pub(crate) fn library_group_by(&self) -> CatalogGroupSort {
        match &self.catalog_view {
            CatalogViewModel::Tracks(tracks) => CatalogGroupSort::Track(tracks.sort),
            CatalogViewModel::Albums(albums) => CatalogGroupSort::Album(albums.sort),
            CatalogViewModel::Album(_) => CatalogGroupSort::Album(DEFAULT_ALBUM_SORT),
            CatalogViewModel::Artists(_) | CatalogViewModel::Artist(_) => CatalogGroupSort::Artist,
        }
    }

    pub(crate) fn set_catalog_query(&mut self, group_and_sort_by: CatalogGroupSort) {
        self.dispatch(AppCommand::SetCatalogQuery(CatalogQuery {
            group_and_sort_by,
            filter: self.tag_filter(),
            requested_range: ALL,
        }));
    }

    pub(crate) fn show_album(&mut self, album_id: tape_core::AlbumId) {
        self.dispatch(AppCommand::SetCatalogQuery(CatalogQuery {
            group_and_sort_by: self.library_group_by(),
            filter: CatalogFilter::Album(album_id),
            requested_range: ALL,
        }));
    }

    pub(crate) fn show_artist(&mut self, artist_id: tape_core::ArtistId) {
        self.dispatch(AppCommand::SetCatalogQuery(CatalogQuery {
            group_and_sort_by: CatalogGroupSort::Artist,
            filter: CatalogFilter::Artist(artist_id),
            requested_range: ALL,
        }));
    }

    pub(crate) fn tag_filter(&self) -> CatalogFilter {
        CatalogFilter::Tags(
            self.tags_view
                .selected_tags
                .as_ref()
                .map(|tags| tags.iter().cloned().collect()),
        )
    }
}

fn prepend_track_sort(attribute: TrackSortAttribute, sort: TrackSortSpec) -> TrackSortSpec {
    [attribute, sort[0], sort[1], sort[2]]
}
