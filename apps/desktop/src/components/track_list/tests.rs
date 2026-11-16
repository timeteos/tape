use super::*;

fn rows(count: usize) -> Vec<TrackRowViewModel> {
    (0..count)
        .map(|index| TrackRowViewModel {
            id: TrackId(index.to_string()),
            title: String::new(),
            artist: String::new(),
            album: None,
            track_number: None,
            disc_number: None,
            artwork_path: None,
            duration_ms: None,
            blob: None,
            file: tape_app::FileStatus::Remote,
            reported_on: Vec::new(),
        })
        .collect()
}

fn ids(ids: &[&str]) -> Vec<TrackId> {
    ids.iter().map(|id| TrackId((*id).to_owned())).collect()
}

#[test]
fn a_secondary_click_toggles_a_row_and_a_shift_click_selects_a_range() {
    let rows = rows(5);
    let (selected, anchor) = select(&rows, 0, &[], None, 1, false);
    assert_eq!((selected.clone(), anchor), (ids(&["1"]), Some(1)));
    let (selected, anchor) = select(&rows, 0, &selected, anchor, 3, true);
    assert_eq!((selected.clone(), anchor), (ids(&["1", "2", "3"]), Some(1)));
    let (selected, anchor) = select(&rows, 0, &selected, anchor, 2, false);
    assert_eq!((selected, anchor), (ids(&["1", "3"]), Some(2)));
    // Shift without an anchor toggles.
    assert_eq!(select(&rows, 0, &[], None, 4, true), (ids(&["4"]), Some(4)));
}

#[test]
fn rows_are_indices_into_the_listing_of_which_a_window_is_loaded() {
    // Rows "0".."4" are the listing's rows 100..105.
    let rows = rows(5);
    assert_eq!(
        select(&rows, 100, &[], None, 101, false),
        (ids(&["1"]), Some(101))
    );
    // A row that is not loaded is not selected.
    assert_eq!(select(&rows, 100, &[], None, 7, false), (vec![], None));
    // A range reaching rows before and after the window keeps the loaded ones.
    assert_eq!(
        select(&rows, 100, &[], Some(90), 102, true),
        (ids(&["0", "1", "2"]), Some(90))
    );
    assert_eq!(
        select(&rows, 100, &[], Some(103), 200, true),
        (ids(&[]), Some(103))
    );
}

#[test]
fn a_window_is_asked_for_only_when_visible_rows_are_not_loaded() {
    let loaded = 0..MAX_TRACK_ROWS;
    let total = 10_000;
    // Loaded rows: nothing to ask.
    assert_eq!(window_to_request(&(10..60), &loaded, total, None), None);
    // Past the window: a window starting a quarter before the first visible row.
    let window = window_to_request(&(2000..2050), &loaded, total, None).unwrap();
    assert_eq!(
        window,
        2000 - MAX_TRACK_ROWS / 4..2000 - MAX_TRACK_ROWS / 4 + MAX_TRACK_ROWS
    );
    // Not asked twice.
    assert_eq!(
        window_to_request(&(2000..2050), &loaded, total, Some(&window)),
        None
    );
    // Nor again while it loads and the rows move inside it: a window following
    // them on each frame would make the app drop each answer for the next.
    assert_eq!(
        window_to_request(&(2010..2060), &loaded, total, Some(&window)),
        None
    );
    // Rows past the window asked for: a new one.
    assert_eq!(
        window_to_request(&(3000..3050), &loaded, total, Some(&window)),
        Some(3000 - MAX_TRACK_ROWS / 4..3000 - MAX_TRACK_ROWS / 4 + MAX_TRACK_ROWS)
    );
    // Near the end the window stays inside the listing.
    assert_eq!(
        window_to_request(&(9990..10_000), &loaded, total, None),
        Some(total - MAX_TRACK_ROWS..total)
    );
    // Above the loaded window: most of the new one above the visible rows.
    assert_eq!(
        window_to_request(&(4900..4950), &(5000..6024), total, None),
        Some(4950 + MAX_TRACK_ROWS / 4 - MAX_TRACK_ROWS..4950 + MAX_TRACK_ROWS / 4)
    );
    // Near the start, before the window loaded.
    assert_eq!(
        window_to_request(&(0..50), &(5000..6024), total, None),
        Some(0..MAX_TRACK_ROWS)
    );
}
