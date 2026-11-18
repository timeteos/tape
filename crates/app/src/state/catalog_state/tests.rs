use super::*;
use crate::default_track_sort;
use crate::view_models::sort_first;
use tape_core::{AlbumSort, AlbumSortOrder, TrackSort, TrackSortOrder};

fn tracks() -> Shown {
    Shown::Tracks {
        sort: default_track_sort(),
    }
}

fn by_year() -> AlbumSortSpec {
    let year = AlbumSortOrder::new(AlbumSort::Year, false);
    sort_first(year, &default_album_sort())
}

/// The default sort, by duration first.
fn by_duration() -> TrackSortSpec {
    let duration = TrackSortOrder::new(TrackSort::Duration, false);
    sort_first(duration, &default_track_sort())
}

#[test]
fn browsing_an_album_keeps_sort_page_and_tag_selection() {
    let sort = by_duration();
    let mut state = CatalogState::default();
    state.set_selected_tags(Some(vec![TagId::from("tag:b")]), Shown::Artists);
    state.show(Shown::Tracks { sort });
    state.set_range(400..600);
    let listing = state.library.clone();

    state.open(Page::Album(AlbumId::from("album:1")));
    assert_eq!(state.page, Some(Page::Album(AlbumId::from("album:1"))));
    assert_eq!(state.library, listing);
}

#[test]
fn closing_a_page_restores_the_listing_untouched() {
    let mut state = CatalogState::default();
    state.show(Shown::Albums { sort: by_year() });
    state.set_local_only(true);
    let before = state.clone();

    state.open(Page::Artist(ArtistId::from("artist:1")));
    state.close_page();
    assert_eq!(state, before);
}

#[test]
fn showing_a_listing_closes_the_page() {
    let mut state = CatalogState::default();
    state.open(Page::Album(AlbumId::from("album:1")));
    state.show(Shown::Artists);
    assert_eq!(state.page, None);
    assert_eq!(state.library.shown, Shown::Artists);
}

#[test]
fn a_range_applies_to_any_listing_but_not_while_a_page_is_open() {
    let mut state = CatalogState::default();
    for shown in [Shown::Artists, tracks(), Shown::Albums { sort: by_year() }] {
        state.show(shown);
        state.set_range(200..400);
        assert_eq!(state.library.range, 200..400);
    }

    state.open(Page::Album(AlbumId::from("album:1")));
    let page = state.clone();
    state.set_range(0..50);
    assert_eq!(state, page);

    state.close_page();
    state.set_range(0..50);
    assert_eq!(state.library.range, 0..50);
}

#[test]
fn a_new_listing_or_filter_restarts_the_rows_at_the_first() {
    let mut state = CatalogState::default();
    for asked in [400..600, 0..usize::MAX] {
        let kept = 0..asked.len();
        state.set_range(asked.clone());
        state.show(Shown::Artists);
        assert_eq!(state.library.range, kept);
        state.set_range(asked.clone());
        state.set_selected_tags(None, tracks());
        assert_eq!(state.library.range, kept);
        state.set_range(asked);
        state.set_local_only(true);
        assert_eq!(state.library.range, kept);
    }
}

#[test]
fn a_view_is_a_tag_selection() {
    let tags = |ids: &[&str]| Some(ids.iter().map(|id| TagId::from(*id)).collect::<Vec<_>>());
    for (selection, key) in [(None, ""), (tags(&[]), ":"), (tags(&["a", "b"]), ":a,b")] {
        let selection = crate::TagSelection::from_sorted_tags(selection.as_deref());
        assert_eq!(serde_json::to_value(selection).unwrap(), key);
    }
}

#[test]
fn a_sort_applies_only_to_its_listing_without_a_page() {
    let sort = by_duration();
    let mut state = CatalogState::default();
    let albums = state.clone();
    state.set_track_sort(sort);
    assert_eq!(state, albums);

    state.show(tracks());
    state.open(Page::Album(AlbumId::from("album:1")));
    let page = state.clone();
    state.set_track_sort(sort);
    assert_eq!(state, page);

    state.close_page();
    state.set_track_sort(sort);
    assert_eq!(state.library.shown, Shown::Tracks { sort });
    let tracks_shown = state.clone();
    state.set_album_sort(by_year());
    assert_eq!(state, tracks_shown);
}

#[test]
fn a_sort_change_restarts_the_rows_at_the_first() {
    let mut state = CatalogState::default();
    state.show(tracks());
    state.set_range(400..600);
    state.set_track_sort(by_duration());
    assert_eq!(state.library.range, 0..200);

    state.show(Shown::Albums {
        sort: default_album_sort(),
    });
    state.set_range(400..600);
    state.set_album_sort(by_year());
    assert_eq!(state.library.range, 0..200);
}
