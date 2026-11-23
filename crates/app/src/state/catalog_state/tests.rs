use super::*;
use crate::default_track_sort;
use crate::view_models::sort_first;
use tape_core::{AlbumId, AlbumSort, AlbumSortOrder, ArtistId, TrackSort, TrackSortOrder};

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
    let place = state.library.place();
    state.set_range(&place, 400..600);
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
fn a_range_applies_to_the_active_listing_only_and_not_while_a_page_is_open() {
    let mut state = CatalogState::default();
    for shown in [Shown::Artists, tracks(), Shown::Albums { sort: by_year() }] {
        state.show(shown);
        let place = state.library.place();
        state.set_range(&place, 200..400);
        assert_eq!(state.library.range, 200..400);
    }

    // A stale place from an earlier listing is dropped.
    let stale_albums = state.library.place();
    state.show(tracks());
    state.set_range(&stale_albums, 900..1100);
    assert_eq!(state.library.range, 200..400);

    // Dropped while a page is open.
    let active_tracks = state.library.place();
    state.open(Page::Album(AlbumId::from("album:1")));
    let page = state.clone();
    state.set_range(&active_tracks, 0..50);
    assert_eq!(state, page);

    state.close_page();
    state.set_range(&active_tracks, 0..50);
    assert_eq!(state.library.range, 0..50);
}

#[test]
fn a_new_listing_uses_the_last_window_length_and_returning_restores_its_range() {
    let mut state = CatalogState::default();
    let albums_place = state.library.place();
    state.set_range(&albums_place, 400..600);

    // First time on Artists: starts at 0 with the same window length (200).
    state.show(Shown::Artists);
    assert_eq!(state.library.range, 0..200);
    let artists_place = state.library.place();
    state.set_range(&artists_place, 50..250);

    // First time on a tag: starts at 0 with window length 200.
    let tag_a = vec![TagId::from("tag:a")];
    state.set_selected_tags(Some(tag_a.clone()), tracks());
    assert_eq!(state.library.range, 0..200);
    let tag_place = state.library.place();
    state.set_range(&tag_place, 80..280);

    // Returning to full catalog Albums restores its range and epoch.
    state.set_selected_tags(
        None,
        Shown::Albums {
            sort: default_album_sort(),
        },
    );
    assert_eq!(state.library.range, 400..600);
    assert_eq!(state.library.place(), albums_place);

    // Returning to Artists and to the tag restores their ranges and epochs.
    state.show(Shown::Artists);
    assert_eq!(state.library.range, 50..250);
    assert_eq!(state.library.place(), artists_place);

    state.set_selected_tags(Some(tag_a), tracks());
    assert_eq!(state.library.range, 80..280);
    assert_eq!(state.library.place(), tag_place);
}

#[test]
fn local_only_clears_all_remembered_ranges_and_bumps_epoch() {
    let mut state = CatalogState::default();
    let albums_before = state.library.place();
    state.set_range(&albums_before, 400..600);

    state.show(tracks());
    let tracks_before = state.library.place();
    state.set_range(&tracks_before, 100..300);

    // Toggling local_only on then back off invalidates dormant listings too.
    state.set_local_only(true);
    assert_eq!(state.library.range, 0..200);
    assert_ne!(state.library.place(), tracks_before);

    state.set_local_only(false);
    assert_eq!(state.library.range, 0..200);

    state.show(Shown::Albums {
        sort: default_album_sort(),
    });
    assert_eq!(state.library.range, 0..200);
    assert_ne!(state.library.place(), albums_before);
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
fn a_sort_change_restarts_the_rows_at_the_first_and_drops_stale_ranges() {
    let mut state = CatalogState::default();
    state.show(tracks());
    let before = state.library.place();
    state.set_range(&before, 400..600);
    state.set_track_sort(by_duration());
    assert_eq!(state.library.range, 0..200);
    assert_ne!(state.library.place(), before);
    // Late SetRange for the pre-sort epoch is ignored.
    state.set_range(&before, 400..600);
    assert_eq!(state.library.range, 0..200);

    state.show(Shown::Albums {
        sort: default_album_sort(),
    });
    let albums_before = state.library.place();
    state.set_range(&albums_before, 400..600);
    state.set_album_sort(by_year());
    assert_eq!(state.library.range, 0..200);
    assert_ne!(state.library.place(), albums_before);
}

#[test]
fn empty_range_does_not_zero_out_window_len_for_new_listings() {
    let mut state = CatalogState::default();
    let albums_place = state.library.place();
    state.set_range(&albums_place, 0..0);
    state.show(Shown::Artists);
    assert_eq!(state.library.range, 0..1);
}
