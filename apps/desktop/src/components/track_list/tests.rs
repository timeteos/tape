use super::*;

#[test]
fn loaded_rows_are_not_asked_for() {
    let loaded = 0..MAX_ROWS;
    assert_eq!(
        window_to_request(&(10..60), &loaded, 10_000, None, 0, false),
        None
    );
    // A listing shorter than a window, all loaded.
    assert_eq!(
        window_to_request(&(10..60), &(0..300), 300, None, 0, false),
        None
    );
}

#[test]
fn a_jump_asks_for_the_rows_on_screen_first_then_a_full_window() {
    let total = 10_000;
    // None of the visible rows loaded: them and a screen on each side.
    let first = window_to_request(&(5000..5050), &(0..MAX_ROWS), total, None, 0, false).unwrap();
    assert_eq!(first, 4950..5100);
    // Not asked twice while it loads and the rows move inside it: the app
    // would drop each answer for the next.
    assert_eq!(
        window_to_request(&(5010..5060), &(0..MAX_ROWS), total, Some(&first), 0, false),
        None
    );
    // Once there: a full window, a quarter of it before the visible rows.
    assert_eq!(
        window_to_request(&(5010..5060), &first, total, None, 0, false),
        Some(5010 - MAX_ROWS / 4..5010 - MAX_ROWS / 4 + MAX_ROWS)
    );
    // Not while the list jumps on faster than a full window loads: it
    // would hold up the next jump's rows.
    assert_eq!(
        window_to_request(&(5010..5060), &first, total, None, 5000, false),
        None
    );
    // Near the ends, inside the listing.
    assert_eq!(
        window_to_request(&(9990..10_000), &(0..MAX_ROWS), total, None, 0, false),
        Some(9980..10_000)
    );
    assert_eq!(
        window_to_request(&(0..50), &(5000..6024), total, None, 0, false),
        Some(0..100)
    );
    assert_eq!(
        window_to_request(&(9990..10_000), &(9980..10_000), total, None, 0, false),
        Some(total - MAX_ROWS..total)
    );
}

#[test]
fn a_preloaded_jump_asks_for_a_full_window_at_once() {
    let total = 10_000;
    // Rail rows already cover the visible screen: skip the small jump window
    // and load a full window in one round trip.
    assert_eq!(
        window_to_request(&(5000..5050), &(0..MAX_ROWS), total, None, 0, true),
        Some(5000 - MAX_ROWS / 4..5000 - MAX_ROWS / 4 + MAX_ROWS)
    );
    assert_eq!(
        window_to_request(&(0..50), &(5000..6024), total, None, 0, true),
        Some(0..MAX_ROWS)
    );
    assert_eq!(
        window_to_request(&(9990..10_000), &(0..MAX_ROWS), total, None, 0, true),
        Some(total - MAX_ROWS..total)
    );
}

#[test]
fn rows_past_the_loaded_ones_ask_for_a_window_in_their_direction() {
    let total = 10_000;
    // Below the loaded rows: most of the window below.
    assert_eq!(
        window_to_request(&(1000..1050), &(0..MAX_ROWS), total, None, 0, false),
        Some(1000 - MAX_ROWS / 4..1000 - MAX_ROWS / 4 + MAX_ROWS)
    );
    // Above: most of it above.
    assert_eq!(
        window_to_request(&(4990..5040), &(5000..6024), total, None, 0, false),
        Some(5040 + MAX_ROWS / 4 - MAX_ROWS..5040 + MAX_ROWS / 4)
    );
    // The window the listing allows there is loaded already: nothing.
    assert_eq!(
        window_to_request(
            &(9990..10_000),
            &(total - MAX_ROWS..total),
            total,
            None,
            0,
            false
        ),
        None
    );
}

#[test]
fn a_moving_list_asks_for_the_rows_it_reaches_before_it_reaches_them() {
    let loaded = 0..MAX_ROWS;
    let total = 10_000;
    // Still, with loaded rows on screen: nothing to ask.
    assert_eq!(
        window_to_request(&(950..1000), &loaded, total, None, 0, false),
        None
    );
    // Moving down, it reaches the end of the loaded rows (with a screen
    // ahead) before a window arrives: the next one, an eighth behind.
    let window = window_to_request(&(950..1000), &loaded, total, None, 30, false).unwrap();
    assert_eq!(window, 950 - MAX_ROWS / 8..950 - MAX_ROWS / 8 + MAX_ROWS);
    assert!(window.end >= 1000 + 30 + 50);
    // Not asked again while it loads and has the rows on screen, even if
    // the speed changes: the app would drop its answer.
    assert_eq!(
        window_to_request(&(960..1010), &loaded, total, Some(&window), 300, false),
        None
    );
    // Far enough from the edge: nothing to ask.
    assert_eq!(
        window_to_request(&(500..550), &loaded, total, None, 30, false),
        None
    );
    // Moving up: the window is above.
    assert_eq!(
        window_to_request(&(5100..5150), &(5000..6024), total, None, -80, false),
        Some(5150 + MAX_ROWS / 8 - MAX_ROWS..5150 + MAX_ROWS / 8)
    );
}

#[test]
fn a_fast_list_keeps_its_rows_and_the_ones_it_reaches_in_the_window() {
    let total = 100_000;
    let loaded = 9000..9000 + MAX_ROWS;
    // 400 rows until an answer: the window holds the rows on screen and
    // the ones reached, with less behind them.
    let window = window_to_request(&(10_000..10_050), &loaded, total, None, 400, false).unwrap();
    assert!(window.start <= 10_000 && 10_050 + 400 + 50 <= window.end);
    // A guess far away: the rows needed still fit, with rows behind.
    let window = window_to_request(&(10_000..10_050), &loaded, total, None, 50_000, false).unwrap();
    assert!(window.start + MAX_ROWS / 8 <= 10_000 && 10_050 + MAX_ROWS / 3 <= window.end);
    // Never past the listing.
    assert_eq!(
        window_to_request(
            &(99_500..99_550),
            &(98_800..99_824),
            total,
            None,
            400,
            false
        ),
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
