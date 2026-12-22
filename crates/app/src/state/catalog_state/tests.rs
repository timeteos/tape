use super::*;
use crate::view_models::{sort_first, track_sort_first};
use crate::{
    AlbumSortSpec, GroupBy, Route, StackId, TagSelection, TrackSortSpec, default_album_sort,
    default_track_sort,
};
use tape_core::{AlbumId, AlbumSort, AlbumSortOrder, TagId, TrackSort, TrackSortOrder};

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

/// The listing the app's settings give a request.
fn shown_for(request: RequestType) -> Shown {
    match request {
        RequestType::Home => Shown::Home,
        RequestType::FullLibrary(GroupBy::Track) => tracks(),
        RequestType::FullLibrary(GroupBy::Album) => Shown::default(),
        RequestType::FullLibrary(GroupBy::Artist) => Shown::Artists,
        RequestType::TagView(selection) => Shown::Tracks {
            selection: Some(selection),
            sort: default_track_sort(),
        },
    }
}

fn album(id: &str) -> Route {
    Route::Album(AlbumId::from(id))
}

fn tag(id: &str) -> Route {
    Route::Tag(TagId::from(id))
}

/// `Push` on `stack`, with its current version.
fn open(
    navigation: &mut Navigation,
    stack: StackId,
    route: Route,
    title: &str,
    track: Option<&str>,
) -> bool {
    let version = navigation.version(stack);
    navigation.push(version, stack, route, title.into(), track.map(Into::into))
}

/// `ShowStack`, then `Push` with no track, then the listing follows.
fn push(state: &mut CatalogState, stack: StackId, route: Route) {
    state.navigation.show(stack);
    open(&mut state.navigation, stack, route, "title", None);
    state.follow_stack(true, shown_for);
}

fn routes(state: &CatalogState, stack: StackId) -> Vec<Route> {
    (state.navigation.stack(stack).iter())
        .map(|entry| entry.route.clone())
        .collect()
}

#[test]
fn an_album_over_a_tag_keeps_the_tags_listing_without_a_new_version() {
    let mut state = CatalogState::default();
    push(&mut state, StackId::Library, tag("tag:b"));
    let version = state.version;
    state.set_range(version, 400..600);
    assert_eq!(state.version, version);
    let listing = state.library.clone();
    assert_eq!(listing.selected_tags(), Some(&[TagId::from("tag:b")][..]));

    push(&mut state, StackId::Library, album("album:1"));
    assert_eq!(state.library, listing);
    assert_eq!(state.version, version);

    // Back from the album computes nothing for the listing either.
    let album_entry = state.navigation.top().unwrap().id;
    state.navigation.close(StackId::Library, album_entry);
    state.follow_stack(true, shown_for);
    assert_eq!(state.library, listing);
    assert_eq!(state.version, version);
}

#[test]
fn a_tag_page_over_a_listing_and_back_restores_the_listing_window() {
    let mut state = CatalogState::default();
    push(&mut state, StackId::Library, Route::Listing(GroupBy::Track));
    let version = state.version;
    state.set_range(version, 400..600);
    push(&mut state, StackId::Library, tag("tag:a"));
    assert_ne!(state.version, version);
    let tag_entry = state.navigation.top().unwrap().id;
    state.navigation.close(StackId::Library, tag_entry);
    state.follow_stack(true, shown_for);
    assert_eq!(state.library.shown, tracks());
    assert_eq!(state.library.range, 400..600);
}

#[test]
fn a_tag_page_pushed_again_starts_at_the_top_rows() {
    let mut state = CatalogState::default();
    push(&mut state, StackId::Library, Route::Listing(GroupBy::Track));
    push(&mut state, StackId::Library, tag("tag:a"));
    let version = state.version;
    state.set_range(version, 400..600);
    let tag_entry = state.navigation.top().unwrap().id;
    state.navigation.close(StackId::Library, tag_entry);
    state.follow_stack(true, shown_for);

    open(
        &mut state.navigation,
        StackId::Library,
        tag("tag:a"),
        "a",
        None,
    );
    state.follow_stack(false, shown_for);
    assert_eq!(state.library.range, 0..state.window_len);
}

#[test]
fn a_listing_pushed_again_from_a_root_starts_at_the_top_rows() {
    let mut state = CatalogState::default();
    push(&mut state, StackId::Library, Route::Listing(GroupBy::Track));
    let version = state.version;
    state.set_range(version, 400..600);
    let entry = state.navigation.top().unwrap().id;
    state.navigation.close(StackId::Library, entry);
    state.follow_stack(true, shown_for);
    // The Library root lists nothing: the tracks stay listed, as left.
    assert_eq!(state.library.range, 400..600);

    let track = Route::Listing(GroupBy::Track);
    open(
        &mut state.navigation,
        StackId::Library,
        track,
        "Tracks",
        None,
    );
    state.follow_stack(false, shown_for);
    assert_eq!(state.library.range, 0..state.window_len);
    assert_ne!(state.version, version);
}

#[test]
fn home_shows_the_home_listing_at_its_root_and_the_library_root_leaves_it() {
    let mut state = CatalogState::default();
    state.navigation.show(StackId::Home);
    state.follow_stack(true, shown_for);
    assert!(state.shows_home());

    push(&mut state, StackId::Home, tag("tag:a"));
    assert!(!state.shows_home());
    state.navigation.close_all(StackId::Home);
    state.follow_stack(true, shown_for);
    assert!(state.shows_home());

    // The Library root names no listing: whatever is listed stays.
    state.show(Shown::Artists, false);
    state.navigation.show(StackId::Library);
    let version = state.version;
    state.follow_stack(true, shown_for);
    assert_eq!(state.library.shown, Shown::Artists);
    assert_eq!(state.version, version);
}

#[test]
fn closing_the_picker_and_showing_a_tab_restores_its_listing() {
    let mut state = CatalogState::default();
    push(
        &mut state,
        StackId::Library,
        Route::Listing(GroupBy::Artist),
    );
    assert_eq!(state.library.shown, Shown::Artists);
    push(&mut state, StackId::Picker, tag("tag:a"));
    assert_eq!(
        state.library.selected_tags(),
        Some(&[TagId::from("tag:a")][..])
    );
    // Its stack is untouched while another is shown.
    assert_eq!(
        routes(&state, StackId::Library),
        [Route::Listing(GroupBy::Artist)]
    );

    state.navigation.close_all(StackId::Picker);
    state.navigation.show(StackId::Library);
    state.follow_stack(true, shown_for);
    assert_eq!(state.library.shown, Shown::Artists);
}

#[test]
fn pushing_the_route_on_top_updates_its_track_and_keeps_its_title_without_a_new_entry() {
    let mut navigation = Navigation::default();
    navigation.show(StackId::Search);
    assert!(open(
        &mut navigation,
        StackId::Search,
        album("a"),
        "A",
        None
    ));
    let id = navigation.top().unwrap().id;
    navigation.set_top(album("a"), "Loaded".into());
    let search = StackId::Search;
    assert!(!open(
        &mut navigation,
        search,
        album("a"),
        "Album",
        Some("t:1")
    ));
    let entries = navigation.stack(StackId::Search);
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0].id, id);
    assert_eq!(entries[0].title, "Loaded");
    assert_eq!(entries[0].track, Some("t:1".into()));

    // Under another page, the same route is a new entry.
    open(&mut navigation, StackId::Search, album("b"), "B", None);
    open(&mut navigation, StackId::Search, album("a"), "A", None);
    assert_eq!(navigation.stack(StackId::Search).len(), 3);
}

#[test]
fn close_removes_the_entry_and_those_over_it_and_ignores_unknown_entries() {
    let mut navigation = Navigation::default();
    for id in ["a", "b", "c"] {
        open(&mut navigation, StackId::Desktop, album(id), id, None);
    }
    let entries = navigation.stack(StackId::Desktop).to_vec();
    navigation.close(StackId::Desktop, entries[1].id);
    assert_eq!(navigation.stack(StackId::Desktop), &entries[..1]);

    // A second Back for the same page, or an entry of another stack: nothing.
    navigation.close(StackId::Desktop, entries[1].id);
    navigation.close(StackId::Library, entries[0].id);
    assert_eq!(navigation.stack(StackId::Desktop), &entries[..1]);

    navigation.close(StackId::Desktop, entries[0].id);
    assert!(navigation.stack(StackId::Desktop).is_empty());
}

#[test]
fn a_stacks_version_changes_with_its_entries_and_only_then() {
    let mut navigation = Navigation::default();
    let home = navigation.version(StackId::Home);
    let mut version = navigation.version(StackId::Desktop);
    let mut changes = |navigation: &Navigation, expected: bool| {
        let now = navigation.version(StackId::Desktop);
        assert_eq!(now != version, expected);
        version = now;
    };

    navigation.show(StackId::Desktop);
    changes(&navigation, false);
    open(&mut navigation, StackId::Desktop, album("a"), "A", None);
    changes(&navigation, true);
    // The same push again, with a track or not, adds no entry.
    open(
        &mut navigation,
        StackId::Desktop,
        album("a"),
        "A",
        Some("t:1"),
    );
    changes(&navigation, false);
    navigation.show(StackId::Home);
    navigation.show(StackId::Desktop);
    changes(&navigation, false);
    // A loaded title, a rename: the same entries.
    navigation.set_top(album("b"), "B".into());
    changes(&navigation, false);

    let id = navigation.top().unwrap().id;
    navigation.close(StackId::Library, id);
    changes(&navigation, false);
    navigation.pop_top();
    changes(&navigation, true);
    navigation.pop_top();
    changes(&navigation, false);
    navigation.close(StackId::Desktop, id);
    changes(&navigation, false);
    open(&mut navigation, StackId::Desktop, album("c"), "C", None);
    changes(&navigation, true);
    navigation.close_all(StackId::Home);
    changes(&navigation, false);
    navigation.close_all(StackId::Desktop);
    changes(&navigation, true);

    // Another stack's version stays.
    assert_eq!(navigation.version(StackId::Home), home);
}

#[test]
fn a_push_made_for_entries_that_changed_since_is_dropped() {
    let mut navigation = Navigation::default();
    let stale = navigation.version(StackId::Library);
    open(&mut navigation, StackId::Library, album("a"), "A", None);
    let added = navigation.push(stale, StackId::Library, album("b"), "B".into(), None);
    assert!(!added);
    assert_eq!(navigation.stack(StackId::Library).len(), 1);

    // Showing another stack or loading a title does not make it stale.
    let version = navigation.version(StackId::Library);
    navigation.show(StackId::Search);
    navigation.show(StackId::Library);
    navigation.set_top(album("a"), "Loaded".into());
    assert!(navigation.push(version, StackId::Library, album("b"), "B".into(), None));
}

#[test]
fn close_all_empties_one_stack_and_show_stack_changes_the_one_shown() {
    let mut navigation = Navigation::default();
    open(&mut navigation, StackId::Home, album("a"), "a", None);
    open(&mut navigation, StackId::Library, album("b"), "b", None);
    assert_eq!(navigation.shown, None);
    navigation.show(StackId::Home);
    assert_eq!(navigation.top().unwrap().title, "a");
    navigation.close_all(StackId::Home);
    assert!(navigation.top().is_none());
    assert_eq!(navigation.stack(StackId::Library).len(), 1);
}

#[test]
fn a_range_applies_to_the_active_version_only() {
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

    let current = state.version;
    state.set_range(current, 0..50);
    assert_eq!(state.library.range, 0..50);
}

#[test]
fn a_new_listing_uses_the_initial_window_length_and_returning_restores_its_range() {
    let mut state = CatalogState::with_window_len(200);
    let v = state.version;
    state.set_range(v, 400..600);

    // First time on Artists: starts at 0 with the initial window length (200).
    state.show(Shown::Artists, false);
    assert_eq!(state.library.range, 0..200);
    let v = state.version;
    state.set_range(v, 50..1074);

    // First time on a tag: still starts at 0 with the initial window length (200),
    // unaffected by Artists expanding to MAX_ROWS.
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
    assert_eq!(state.library.range, 50..1074);

    state.show(tag_a, false);
    assert_eq!(state.library.range, 80..280);
}

#[test]
fn local_only_change_starts_at_top_and_drops_stale_ranges() {
    let mut state = CatalogState::with_window_len(200);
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
    let mut state = CatalogState::with_window_len(200);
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
fn desktop_pages_keep_the_listing_and_its_version() {
    let mut state = CatalogState::default();
    state.show(Shown::Artists, false);
    let before = state.version;
    push(&mut state, StackId::Desktop, album("a"));
    push(&mut state, StackId::Desktop, album("b"));
    assert_eq!(state.version, before);
    assert_eq!(state.library.shown, Shown::Artists);
}

#[test]
fn empty_range_does_not_zero_out_window_len_for_new_listings() {
    let mut state = CatalogState::with_window_len(200);
    let v = state.version;
    state.set_range(v, 0..0);
    state.show(Shown::Artists, false);
    assert_eq!(state.library.range, 0..200);
}

#[test]
fn custom_initial_window_len_applies_to_listings_and_clamps() {
    let mut state = CatalogState::with_window_len(256);
    assert_eq!(state.library.range, 0..256);
    state.show(Shown::Artists, false);
    assert_eq!(state.library.range, 0..256);

    assert_eq!(CatalogState::with_window_len(0).library.range, 0..1);
    assert_eq!(
        CatalogState::with_window_len(crate::MAX_ROWS * 4)
            .library
            .range,
        0..crate::MAX_ROWS
    );
}
