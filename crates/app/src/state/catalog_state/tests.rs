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
fn a_tag_change_keeps_the_number_of_rows_asked_for() {
    let mut state = CatalogState::default();
    for (asked, kept) in [(400..600, 0..200), (0..usize::MAX, 0..usize::MAX)] {
        state.apply_query(CatalogQuery {
            group_and_sort_by: CatalogGroupSort::Track(crate::DEFAULT_TRACK_SORT),
            filter: CatalogFilter::Tags(None),
            requested_range: asked,
        });
        state.set_selected_tags(None);
        assert_eq!(state.requested_range, kept);
    }
}

#[test]
fn deleting_a_selected_tag_only_drops_that_tag() {
    let mut state = CatalogState::default();
    state.set_selected_tags(Some(vec![TagId::from("tag:b"), TagId::from("tag:a")]));
    state.retain_tags(|tag| tag.0 != "tag:a");
    assert_eq!(state.selected_tags, Some(vec![TagId::from("tag:b")]));
}
