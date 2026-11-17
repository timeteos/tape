use super::*;
use crate::view_models::sort_first;
use crate::{AlbumSortKey, SortBy, SortOrder, TrackSortKey, default_track_sort};

fn tracks(range: Range<usize>) -> Shown {
    Shown::Tracks {
        sort: default_track_sort(),
        range,
    }
}

fn by_year() -> AlbumSortSpec {
    let year = SortBy {
        key: AlbumSortKey::Year,
        order: SortOrder::Down,
    };
    sort_first(year, &default_album_sort())
}

/// The default sort, by duration first.
fn by_duration() -> TrackSortSpec {
    let duration = SortBy {
        key: TrackSortKey::Duration,
        order: SortOrder::Down,
    };
    sort_first(duration, &default_track_sort())
}

#[test]
fn browsing_an_album_keeps_sort_page_and_tag_selection() {
    let sort = by_duration();
    let mut state = CatalogState::default();
    state.set_selected_tags(Some(vec![TagId::from("tag:b")]), Shown::Artists);
    state.show(Shown::Tracks {
        sort,
        range: 400..600,
    });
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
fn a_track_range_applies_only_while_tracks_are_shown() {
    let mut state = CatalogState::default();
    let albums = state.clone();
    state.set_track_range(0..50);
    assert_eq!(state, albums);

    state.show(tracks(0..200));
    state.open(Page::Album(AlbumId::from("album:1")));
    let page = state.clone();
    state.set_track_range(200..400);
    assert_eq!(state, page);

    state.close_page();
    state.set_track_range(200..400);
    assert_eq!(state.library.shown, tracks(200..400));
}

#[test]
fn a_tag_change_keeps_the_number_of_rows_asked_for() {
    let mut state = CatalogState::default();
    for (asked, kept) in [(400..600, 0..200), (0..usize::MAX, 0..usize::MAX)] {
        state.show(tracks(asked.clone()));
        state.set_selected_tags(None, tracks(asked));
        assert_eq!(state.library.shown, tracks(kept));
    }
}

#[test]
fn a_view_is_a_tag_selection() {
    let tags = |ids: &[&str]| Some(ids.iter().map(|id| TagId::from(*id)).collect());
    assert_eq!(selection_key(&None), "");
    assert_eq!(selection_key(&tags(&[])), ":");
    assert_eq!(selection_key(&tags(&["a", "b"])), ":a,b");
}

#[test]
fn a_sort_applies_only_to_its_listing_without_a_page() {
    let sort = by_duration();
    let mut state = CatalogState::default();
    let albums = state.clone();
    state.set_track_sort(sort);
    assert_eq!(state, albums);

    state.show(tracks(0..200));
    state.open(Page::Album(AlbumId::from("album:1")));
    let page = state.clone();
    state.set_track_sort(sort);
    assert_eq!(state, page);

    state.close_page();
    state.set_track_sort(sort);
    assert_eq!(
        state.library.shown,
        Shown::Tracks {
            sort,
            range: 0..200
        }
    );
    let tracks_shown = state.clone();
    state.set_album_sort(by_year());
    assert_eq!(state, tracks_shown);
}

#[test]
fn a_sort_change_restarts_the_rows_at_the_first() {
    let mut state = CatalogState::default();
    state.show(tracks(400..600));
    state.set_track_sort(by_duration());
    assert_eq!(
        state.library.shown,
        Shown::Tracks {
            sort: by_duration(),
            range: 0..200
        }
    );
}
