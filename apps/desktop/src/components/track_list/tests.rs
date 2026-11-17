use super::*;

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
