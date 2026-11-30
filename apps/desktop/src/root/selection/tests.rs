use super::*;
use tape_app::{AlbumViewModel, ArtistViewModel, CollectionFiles, TrackRowViewModel};
use tape_core::{AlbumId, ArtistId};

fn rows(count: usize) -> Vec<TrackId> {
    (0..count).map(|index| TrackId(index.to_string())).collect()
}

fn ids(ids: &[&str]) -> Vec<TrackId> {
    ids.iter().map(|id| TrackId((*id).to_owned())).collect()
}

/// The selection after these clicks (`(index, shift)`) on `rows`, loaded
/// from row `first` of the listing, with its anchor.
fn clicks(
    rows: &[TrackId],
    first: usize,
    clicks: &[(usize, bool)],
) -> (Vec<TrackId>, Option<usize>) {
    let mut selection = RowSelection::default();
    for &(index, extend) in clicks {
        selection.click(rows, first, index, extend);
    }
    (selection.ids(), selection.anchor)
}

#[test]
fn a_secondary_click_toggles_a_row_and_a_shift_click_selects_a_range() {
    let rows = rows(5);
    assert_eq!(clicks(&rows, 0, &[(1, false)]), (ids(&["1"]), Some(1)));
    assert_eq!(
        clicks(&rows, 0, &[(1, false), (3, true)]),
        (ids(&["1", "2", "3"]), Some(1))
    );
    assert_eq!(
        clicks(&rows, 0, &[(1, false), (3, true), (2, false)]),
        (ids(&["1", "3"]), Some(2))
    );
    // Shift without an anchor toggles.
    assert_eq!(clicks(&rows, 0, &[(4, true)]), (ids(&["4"]), Some(4)));
}

#[test]
fn rows_are_indices_into_the_listing_of_which_a_window_is_loaded() {
    // Rows "0".."4" are the listing's rows 100..105.
    let rows = rows(5);
    assert_eq!(
        clicks(&rows, 100, &[(101, false)]),
        (ids(&["1"]), Some(101))
    );
    // A row that is not loaded is not selected.
    assert_eq!(clicks(&rows, 100, &[(7, false)]), (vec![], None));
    // A range from an anchor in a window no longer loaded keeps the loaded
    // rows of it.
    let mut selection = RowSelection::default();
    selection.click(&self::rows(100), 0, 90, false);
    selection.click(&rows, 100, 102, true);
    assert_eq!(
        (selection.ids(), selection.anchor),
        (ids(&["0", "1", "2"]), Some(90))
    );
}

#[test]
fn a_selection_across_windows_keeps_the_listing_order() {
    // Row 1500 selected in a window loaded from row 1024, then row 100 in
    // the window from row 0: the listing's order, not the clicks'.
    let mut selection = RowSelection::default();
    let late: Vec<TrackId> = (1024..2048).map(|i| TrackId(i.to_string())).collect();
    let early: Vec<TrackId> = (0..1024).map(|i| TrackId(i.to_string())).collect();
    selection.click(&late, 1024, 1500, false);
    selection.click(&early, 0, 100, false);
    assert_eq!(selection.ids(), ids(&["100", "1500"]));
}

fn track(id: &str) -> TrackRowViewModel {
    TrackRowViewModel {
        id: TrackId(id.to_owned()),
        title: String::new(),
        artist: String::new(),
        artist_id: None,
        album: None,
        album_id: None,
        track_number: None,
        disc_number: None,
        year: None,
        artwork_path: None,
        cover_path: None,
        duration_ms: None,
        blob: None,
        file: tape_app::FileStatus::Remote,
        reported_on: Vec::new(),
    }
}

fn album(tracks: &[&str]) -> AlbumViewModel {
    AlbumViewModel {
        id: AlbumId("a".to_owned()),
        name: String::new(),
        artist_name: String::new(),
        year: None,
        artwork_path: None,
        cover: None,
        files: CollectionFiles::default(),
        tracks: tracks.iter().map(|id| track(id)).collect(),
        discs: Vec::new(),
    }
}

#[test]
fn a_page_numbers_its_rows_through_its_albums() {
    let artist = ArtistViewModel {
        id: ArtistId("x".to_owned()),
        name: String::new(),
        files: CollectionFiles::default(),
        albums: vec![album(&["a", "b"]), album(&["c"])],
    };
    assert_eq!(
        shown_tracks(&CatalogViewModel::Artist {
            version: Default::default(),
            artist,
        }),
        (0, ids(&["a", "b", "c"]))
    );
    assert_eq!(
        shown_tracks(&CatalogViewModel::Album {
            version: Default::default(),
            album: album(&["d"]),
        }),
        (0, ids(&["d"]))
    );
}

#[test]
fn a_track_is_selected_only_in_the_surface_that_owns_the_selection() {
    let track = TrackId::from("a");
    let mut rows = RowSelection::default();
    rows.click(std::slice::from_ref(&track), 0, 0, false);
    let selection = Selection::Tracks {
        in_panel: true,
        rows,
    };
    assert!(selection.contains_track(&track, true));
    assert!(!selection.contains_track(&track, false));
}

#[test]
fn an_action_takes_the_selection_only_when_it_holds_the_item() {
    let albums = |ids: &[&str]| {
        ids.iter()
            .map(|id| AlbumId((*id).to_owned()))
            .collect::<Vec<_>>()
    };
    let mut rows = RowSelection::default();
    rows.click(&albums(&["a", "b", "c"]), 0, 0, false);
    rows.click(&albums(&["a", "b", "c"]), 0, 2, true);
    let selection = Selection::Albums(rows);
    let page = |id: &str| Page::Album(AlbumId(id.to_owned()));
    assert_eq!(
        selection.collections_with(&page("b")),
        Collections::Albums(albums(&["a", "b", "c"]))
    );
    assert_eq!(
        selection.collections_with(&page("z")),
        Collections::Albums(albums(&["z"]))
    );
    // An artist is never part of an album selection.
    let artist = Page::Artist(ArtistId("a".to_owned()));
    assert!(!selection.contains(&artist));
    assert!(selection.tracks().is_empty());
}

#[test]
fn a_row_that_moved_is_toggled_by_its_id_not_held_twice() {
    // "b" was selected at row 1, then the rows moved: it is at row 0 now.
    let mut selection = RowSelection::default();
    selection.click(&ids(&["a", "b"]), 0, 1, false);
    selection.click(&ids(&["b"]), 0, 0, false);
    assert_eq!(selection.ids(), Vec::<TrackId>::new());
    selection.click(&ids(&["b"]), 0, 0, false);
    assert_eq!(selection.ids(), ids(&["b"]));
}

#[test]
fn a_selection_holds_while_its_loaded_rows_keep_their_ids() {
    let albums = |ids: &[&str]| {
        ids.iter()
            .map(|id| AlbumId((*id).to_owned()))
            .collect::<Vec<_>>()
    };
    let mut rows = RowSelection::default();
    rows.click(&albums(&["a", "b", "c"]), 10, 11, false);
    // Rows not loaded say nothing; loaded ones must still hold "b".
    assert!(rows.holds(&albums(&["x"]), 0));
    assert!(rows.holds(&albums(&["a", "b"]), 10));
    // "a" was inserted ahead: row 11 is now "a", "b" moved to 12.
    assert!(!rows.holds(&albums(&["z", "a", "b"]), 10));
}
