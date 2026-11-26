use super::*;
use crate::view_models::{sort_first, track_sort_first};
use crate::{
    AlbumSortSpec, GroupBy, TagSelection, TrackSortSpec, default_album_sort, default_track_sort,
};
use tape_core::{AlbumId, AlbumSort, AlbumSortOrder, ArtistId, TagId, TrackSort, TrackSortOrder};

fn tracks() -> Shown {
    tracks_sorted(default_track_sort())
}

fn tracks_sorted(sort: TrackSortSpec) -> Shown {
    Shown::Tracks {
        selection: None,
        sort,
    }
}

fn by_year() -> AlbumSortSpec {
    let year = AlbumSortOrder::new(AlbumSort::Year, false);
    sort_first(year, &default_album_sort())
}

/// The default sort, by duration first.
fn by_duration() -> TrackSortSpec {
    let duration = TrackSortOrder::new(TrackSort::Duration, false);
    track_sort_first(duration, &default_track_sort())
}

#[test]
fn browsing_an_album_keeps_sort_page_and_tag_selection() {
    let sort = by_duration();
    let mut state = CatalogState::default();
    state.show(
        Shown::Tracks {
            selection: Some(TagSelection::new(vec!["tag:b".into()])),
            sort,
        },
        false,
    );
    let version = state.version;
    state.set_range(version, 400..600);
    assert_eq!(state.version, version);
    let listing = state.library.clone();

    state.open(Page::Album(AlbumId::from("album:1")));
    assert_eq!(state.page, Some(Page::Album(AlbumId::from("album:1"))));
    assert_eq!(state.library, listing);
    assert_ne!(state.version, version);
}

#[test]
fn closing_a_page_restores_the_listing_untouched_with_a_fresh_version() {
    let mut state = CatalogState::default();
    state.show(Shown::Albums { sort: by_year() }, true);
    let before_library = state.library.clone();
    let before_version = state.version;

    state.open(Page::Artist(ArtistId::from("artist:1")));
    let page_version = state.version;
    assert_ne!(page_version, before_version);

    state.close_page();
    assert_eq!(state.page, None);
    assert_eq!(state.library, before_library);
    assert_ne!(state.version, page_version);
    assert_ne!(state.version, before_version);
}

#[test]
fn showing_a_listing_closes_the_page() {
    let mut state = CatalogState::default();
    state.open(Page::Album(AlbumId::from("album:1")));
    let page_version = state.version;
    state.show(Shown::Artists, false);
    assert_eq!(state.page, None);
    assert_eq!(state.library.shown, Shown::Artists);
    assert_ne!(state.version, page_version);
}

#[test]
fn a_range_applies_to_the_active_version_only_and_not_while_a_page_is_open() {
    let mut state = CatalogState::default();
    for shown in [Shown::Artists, tracks(), Shown::Albums { sort: by_year() }] {
        state.show(shown, false);
        let version = state.version;
        state.set_range(version, 200..400);
        assert_eq!(state.library.range, 200..400);
        assert_eq!(state.version, version);
    }

    // A stale version from an earlier listing is dropped.
    let stale_albums = state.version;
    state.show(tracks(), false);
    state.set_range(stale_albums, 900..1100);
    assert_eq!(state.library.range, 200..400);

    // Dropped while a page is open, and old version stays stale even after closing.
    let active_tracks = state.version;
    state.open(Page::Album(AlbumId::from("album:1")));
    let page = state.clone();
    state.set_range(active_tracks, 0..50);
    state.set_range(state.version, 0..50);
    assert_eq!(state, page);

    state.close_page();
    state.set_range(active_tracks, 0..50);
    assert_eq!(state.library.range, 200..400);
    let reopened = state.version;
    state.set_range(reopened, 0..50);
    assert_eq!(state.library.range, 0..50);
}

#[test]
fn a_new_listing_uses_the_last_window_length_and_returning_restores_its_range() {
    let mut state = CatalogState::default();
    let v = state.version;
    state.set_range(v, 400..600);

    // First time on Artists: starts at 0 with the same window length (200).
    state.show(Shown::Artists, false);
    assert_eq!(state.library.range, 0..200);
    let v = state.version;
    state.set_range(v, 50..250);

    // First time on a tag: starts at 0 with window length 200.
    let tag_a = Shown::Tracks {
        selection: Some(TagSelection::new(vec!["tag:a".into()])),
        sort: default_track_sort(),
    };
    state.show(tag_a.clone(), false);
    assert_eq!(state.library.range, 0..200);
    let v = state.version;
    state.set_range(v, 80..280);

    // Returning to full catalog Albums restores its range with a fresh version.
    state.show(
        Shown::Albums {
            sort: default_album_sort(),
        },
        false,
    );
    assert_eq!(state.library.range, 400..600);

    // Returning to Artists and to the tag restores their ranges.
    state.show(Shown::Artists, false);
    assert_eq!(state.library.range, 50..250);

    state.show(tag_a, false);
    assert_eq!(state.library.range, 80..280);
}

#[test]
fn local_only_change_starts_at_top_and_drops_stale_ranges() {
    let mut state = CatalogState::default();
    let v = state.version;
    state.set_range(v, 400..600);

    state.show(tracks(), false);
    let tracks_before = state.version;
    state.set_range(tracks_before, 100..300);

    // Toggling local_only on restarts Tracks at the top and rejects the old version.
    state.show(tracks(), true);
    assert_eq!(state.library.range, 0..200);
    assert_ne!(state.version, tracks_before);
    state.set_range(tracks_before, 100..300);
    assert_eq!(state.library.range, 0..200);

    // Visiting Albums under local_only=true does not restore the local_only=false range.
    state.show(
        Shown::Albums {
            sort: default_album_sort(),
        },
        true,
    );
    assert_eq!(state.library.range, 0..200);
}

#[test]
fn tag_view_identity_uses_the_canonical_set() {
    let selection =
        |ids: &[&str]| TagSelection::new(ids.iter().map(|id| TagId::from(*id)).collect());
    assert_eq!(selection(&["b", "a", "a"]), selection(&["a", "b"]));
    assert_ne!(
        RequestType::TagView(selection(&[])),
        RequestType::FullLibrary(GroupBy::Track)
    );
}

#[test]
fn a_sort_change_restarts_the_rows_at_the_first_and_drops_stale_ranges() {
    let mut state = CatalogState::default();
    state.show(tracks(), false);
    let before = state.version;
    state.set_range(before, 400..600);
    state.show(tracks_sorted(by_duration()), false);
    assert_eq!(state.library.range, 0..200);
    assert_ne!(state.version, before);
    // Late SetRange for the pre-sort version is ignored.
    state.set_range(before, 400..600);
    assert_eq!(state.library.range, 0..200);

    state.show(
        Shown::Albums {
            sort: default_album_sort(),
        },
        false,
    );
    let albums_before = state.version;
    state.set_range(albums_before, 400..600);
    state.show(Shown::Albums { sort: by_year() }, false);
    assert_eq!(state.library.range, 0..200);
    assert_ne!(state.version, albums_before);
}

#[test]
fn panel_changes_keep_version_unless_closing_a_page() {
    let mut state = CatalogState::default();
    let v = state.version;
    state.show_in_panel(Page::Album(AlbumId::from("a")));
    assert_eq!(state.version, v);
    state.hide_panel();
    assert_eq!(state.version, v);

    state.open(Page::Album(AlbumId::from("a")));
    let page_v = state.version;
    assert_ne!(page_v, v);
    state.show_in_panel(Page::Album(AlbumId::from("b")));
    assert_eq!(state.page, None);
    assert_ne!(state.version, page_v);
}

#[test]
fn empty_range_does_not_zero_out_window_len_for_new_listings() {
    let mut state = CatalogState::default();
    let v = state.version;
    state.set_range(v, 0..0);
    state.show(Shown::Artists, false);
    assert_eq!(state.library.range, 0..1);
}
