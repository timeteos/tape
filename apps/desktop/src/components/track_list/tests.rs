use super::*;

#[test]
fn a_window_is_asked_for_only_when_visible_rows_are_not_loaded() {
    let loaded = 0..MAX_ROWS;
    let total = 10_000;
    // Loaded rows: nothing to ask.
    assert_eq!(window_to_request(&(10..60), &loaded, total, None, 0), None);
    // Past the window: a window starting a quarter before the first visible row.
    let window = window_to_request(&(2000..2050), &loaded, total, None, 0).unwrap();
    assert_eq!(window, 2000 - MAX_ROWS / 4..2000 - MAX_ROWS / 4 + MAX_ROWS);
    // Not asked twice.
    assert_eq!(
        window_to_request(&(2000..2050), &loaded, total, Some(&window), 0),
        None
    );
    // Nor again while it loads and the rows move inside it: a window following
    // them on each frame would make the app drop each answer for the next.
    assert_eq!(
        window_to_request(&(2010..2060), &loaded, total, Some(&window), 0),
        None
    );
    // Rows past the window asked for: a new one.
    assert_eq!(
        window_to_request(&(3000..3050), &loaded, total, Some(&window), 0),
        Some(3000 - MAX_ROWS / 4..3000 - MAX_ROWS / 4 + MAX_ROWS)
    );
    // Near the end the window stays inside the listing.
    assert_eq!(
        window_to_request(&(9990..10_000), &loaded, total, None, 0),
        Some(total - MAX_ROWS..total)
    );
    // Above the loaded window: most of the new one above the visible rows.
    assert_eq!(
        window_to_request(&(4900..4950), &(5000..6024), total, None, 0),
        Some(4950 + MAX_ROWS / 4 - MAX_ROWS..4950 + MAX_ROWS / 4)
    );
    // Near the start, before the window loaded.
    assert_eq!(
        window_to_request(&(0..50), &(5000..6024), total, None, 0),
        Some(0..MAX_ROWS)
    );
}

#[test]
fn a_moving_list_asks_for_the_rows_it_reaches_before_it_reaches_them() {
    let loaded = 0..MAX_ROWS;
    let total = 10_000;
    // Still, with loaded rows on screen: nothing to ask.
    assert_eq!(
        window_to_request(&(950..1000), &loaded, total, None, 0),
        None
    );
    // Moving down, it reaches the end of the loaded rows (with a screen
    // ahead) before a window arrives: the next one, an eighth behind.
    let needed_end = 1000 + 30 + 50;
    let window = window_to_request(&(950..1000), &loaded, total, None, 30).unwrap();
    assert_eq!(window, 950 - MAX_ROWS / 8..950 - MAX_ROWS / 8 + MAX_ROWS);
    assert!(window.end >= needed_end);
    // Not asked again while it loads and holds the rows reached.
    assert_eq!(
        window_to_request(&(960..1010), &loaded, total, Some(&window), 30),
        None
    );
    // Far enough from the edge: nothing to ask.
    assert_eq!(
        window_to_request(&(500..550), &loaded, total, None, 30),
        None
    );
    // Moving up: the window is above.
    assert_eq!(
        window_to_request(&(5100..5150), &(5000..6024), total, None, -80),
        Some(5150 + MAX_ROWS / 8 - MAX_ROWS..5150 + MAX_ROWS / 8)
    );
}

#[test]
fn a_fast_list_keeps_its_rows_and_the_ones_it_reaches_in_the_window() {
    let total = 100_000;
    // 400 rows until an answer: the window holds the rows on screen and
    // the ones reached, with less behind them.
    let window = window_to_request(&(10_000..10_050), &(0..MAX_ROWS), total, None, 400).unwrap();
    assert!(window.start <= 10_000 && 10_050 + 400 + 50 <= window.end);
    // A jump far away is a guess: at most half a window ahead.
    let window = window_to_request(&(10_000..10_050), &(0..MAX_ROWS), total, None, 50_000).unwrap();
    assert!(window.start <= 10_000 && 10_050 + MAX_ROWS / 2 + 50 <= window.end);
    // Never past the listing.
    assert_eq!(
        window_to_request(&(99_900..99_950), &(0..MAX_ROWS), total, None, 400),
        Some(total - MAX_ROWS..total)
    );
}

#[test]
fn the_speed_follows_the_rows_and_stops_after_a_pause() {
    let start = Instant::now();
    let mut motion = ScrollMotion::default();
    motion.observe(start, 0);
    for frame in 1..=10 {
        motion.observe(
            start + Duration::from_millis(16 * frame),
            10 * frame as usize,
        );
    }
    // 10 rows a frame of 16 ms: 625 rows a second.
    assert_eq!(motion.travel(Duration::from_millis(100)), 62);
    motion.observe(start + Duration::from_secs(1), 100);
    assert_eq!(motion.travel(Duration::from_millis(100)), 0);
}
