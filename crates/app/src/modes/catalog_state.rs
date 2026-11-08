use std::collections::HashSet;
use std::ops::Range;

use tape_core::{AlbumId, ArtistId, TagId};

use crate::{CatalogFilter, CatalogGroupSort, CatalogQuery, DEFAULT_ALBUM_SORT};

/// The page requested when a new result set is shown.
pub(crate) const FIRST_PAGE: Range<usize> = 0..200;

/// What part of the library the catalog is showing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum CatalogScope {
    /// The whole library, narrowed by the tag selection.
    Library,
    Album(AlbumId),
    Artist(ArtistId),
}

/// Source of truth for what the catalog should show.
///
/// View models (`CatalogViewModel`, `TagsViewModel::selected_tags`) are
/// derived from this state; controllers never reconstruct it from them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct CatalogState {
    pub(crate) group_and_sort_by: CatalogGroupSort,
    pub(crate) scope: CatalogScope,
    /// `None`: no tag filter. `Some(empty)`: tracks without tags.
    /// Kept sorted and de-duplicated. Preserved while browsing an album or
    /// artist, so going back to the library restores it.
    pub(crate) selected_tags: Option<Vec<TagId>>,
    /// Free-text search over title, artist and album, applied to library
    /// listings (tracks and albums). Empty means no search.
    pub(crate) search: String,
    /// Only what is on this device, in library listings. Pages of an album
    /// or an artist ignore it.
    pub(crate) local_only: bool,
    pub(crate) requested_range: Range<usize>,
}

impl Default for CatalogState {
    fn default() -> Self {
        Self {
            group_and_sort_by: CatalogGroupSort::Album(DEFAULT_ALBUM_SORT),
            scope: CatalogScope::Library,
            selected_tags: None,
            search: String::new(),
            local_only: false,
            requested_range: FIRST_PAGE,
        }
    }
}

impl CatalogState {
    /// Apply a query sent by a frontend.
    pub(crate) fn apply_query(&mut self, query: CatalogQuery) {
        self.group_and_sort_by = query.group_and_sort_by;
        self.requested_range = query.requested_range;
        match query.filter {
            CatalogFilter::Tags(tags) => {
                self.scope = CatalogScope::Library;
                self.selected_tags = normalize(tags.map(|tags| tags.into_iter().collect()));
            }
            CatalogFilter::Album(id) => self.scope = CatalogScope::Album(id),
            CatalogFilter::Artist(id) => self.scope = CatalogScope::Artist(id),
        }
    }

    /// Change the tag selection; shows the (filtered) library from its start.
    pub(crate) fn set_selected_tags(&mut self, tags: Option<Vec<TagId>>) {
        self.selected_tags = normalize(tags);
        self.scope = CatalogScope::Library;
        self.requested_range = FIRST_PAGE;
    }

    /// Change the search text; shows the (filtered) library from its start.
    pub(crate) fn set_search(&mut self, search: String) {
        self.search = search.trim().to_owned();
        self.scope = CatalogScope::Library;
        self.requested_range = FIRST_PAGE;
    }

    /// Show only what is on this device; shows the (filtered) library from
    /// its start.
    pub(crate) fn set_local_only(&mut self, local_only: bool) {
        self.local_only = local_only;
        self.scope = CatalogScope::Library;
        self.requested_range = FIRST_PAGE;
    }

    /// Drop selected tags that no longer exist.
    pub(crate) fn retain_tags(&mut self, exists: impl Fn(&TagId) -> bool) {
        if let Some(tags) = self.selected_tags.as_mut() {
            tags.retain(|tag| exists(tag));
        }
    }

    /// The catalog query this state corresponds to.
    pub(crate) fn query(&self) -> CatalogQuery {
        let filter = match &self.scope {
            CatalogScope::Library => CatalogFilter::Tags(
                self.selected_tags
                    .as_ref()
                    .map(|tags| tags.iter().cloned().collect::<HashSet<_>>()),
            ),
            CatalogScope::Album(id) => CatalogFilter::Album(id.clone()),
            CatalogScope::Artist(id) => CatalogFilter::Artist(id.clone()),
        };
        CatalogQuery {
            group_and_sort_by: self.group_and_sort_by,
            filter,
            requested_range: self.requested_range.clone(),
        }
    }
}

fn normalize(tags: Option<Vec<TagId>>) -> Option<Vec<TagId>> {
    tags.map(|mut tags| {
        tags.sort();
        tags.dedup();
        tags
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{AlbumSortAttribute, SortOrder, TrackSortAttribute};

    #[test]
    fn browsing_an_album_keeps_sort_page_and_tag_selection() {
        let sort = [
            TrackSortAttribute::Title(SortOrder::Up),
            TrackSortAttribute::Artist(SortOrder::Up),
            TrackSortAttribute::Album(SortOrder::Up),
            TrackSortAttribute::Duration(SortOrder::Down),
        ];
        let mut state = CatalogState::default();
        state.apply_query(CatalogQuery {
            group_and_sort_by: CatalogGroupSort::Track(sort),
            filter: CatalogFilter::Tags(Some([TagId::from("tag:b")].into())),
            requested_range: 400..600,
        });

        let album_sort = [AlbumSortAttribute::Year(SortOrder::Up); 2];
        state.apply_query(CatalogQuery {
            group_and_sort_by: CatalogGroupSort::Album(album_sort),
            filter: CatalogFilter::Album(AlbumId::from("album:1")),
            requested_range: FIRST_PAGE,
        });

        // The album query re-derived from state is exactly what was requested...
        assert_eq!(
            state.query().filter,
            CatalogFilter::Album(AlbumId::from("album:1"))
        );
        assert_eq!(
            state.query().group_and_sort_by,
            CatalogGroupSort::Album(album_sort)
        );
        // ...and the tag selection survives while browsing the album.
        assert_eq!(state.selected_tags, Some(vec![TagId::from("tag:b")]));
    }

    #[test]
    fn deleting_a_selected_tag_only_drops_that_tag() {
        let mut state = CatalogState::default();
        state.set_selected_tags(Some(vec![TagId::from("tag:b"), TagId::from("tag:a")]));
        state.retain_tags(|tag| tag.0 != "tag:a");
        assert_eq!(state.selected_tags, Some(vec![TagId::from("tag:b")]));
    }
}
