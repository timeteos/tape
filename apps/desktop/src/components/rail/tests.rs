use super::*;

#[test]
fn ticks_sit_at_their_rows_share_of_the_rail() {
    let height = px(200.);
    // 100 rows, 2 to a tick: 50 ticks.
    assert_eq!(tick_y(0, 2, 100, height), px(0.));
    assert_eq!(tick_y(25, 2, 100, height), px(100.));
    assert_eq!(tick_y(49, 2, 100, height), px(196.));
}

#[test]
fn the_nearest_tick_is_found_from_a_height() {
    let height = px(200.);
    assert_eq!(nearest_tick(px(0.), 2, 100, height, 50), 0);
    assert_eq!(nearest_tick(px(100.), 2, 100, height, 50), 25);
    // Closer to tick 25 (100 px) than to tick 26 (104 px).
    assert_eq!(nearest_tick(px(101.), 2, 100, height, 50), 25);
    assert_eq!(nearest_tick(px(103.), 2, 100, height, 50), 26);
    // Off the rail: the first and the last.
    assert_eq!(nearest_tick(px(-5.), 2, 100, height, 50), 0);
    assert_eq!(nearest_tick(px(500.), 2, 100, height, 50), 49);
}

#[test]
fn the_current_tick_is_the_one_of_the_first_row_on_screen() {
    assert_eq!(current_tick(0, 4, 25), 0);
    assert_eq!(current_tick(3, 4, 25), 0);
    assert_eq!(current_tick(4, 4, 25), 1);
    assert_eq!(current_tick(99, 4, 25), 24);
    assert_eq!(current_tick(500, 4, 25), 24);
}

#[test]
fn the_first_row_on_screen_comes_from_the_scroll_offset() {
    assert_eq!(first_row(px(0.), px(36.), 1), 0);
    assert_eq!(first_row(px(360.), px(36.), 1), 10);
    assert_eq!(first_row(px(-20.), px(36.), 1), 0);
    // A line counts once its top is on screen: the list floors.
    assert_eq!(first_row(px(359.), px(36.), 1), 9);
    assert_eq!(first_row(px(377.), px(36.), 1), 10);
    // A grid of 5 columns: the first row of the line.
    assert_eq!(first_row(px(300.), px(100.), 5), 15);
}

#[test]
fn a_jump_puts_the_line_at_the_top_without_scrolling_past_the_end() {
    assert_eq!(line_offset(10, 1, px(36.), px(0.), px(1000.)), px(360.));
    assert_eq!(line_offset(10, 1, px(36.), px(0.), px(100.)), px(100.));
    // Row 17 of a grid of 5 columns is in line 3.
    assert_eq!(line_offset(17, 5, px(100.), px(0.), px(1000.)), px(300.));
}

#[test]
fn the_top_padding_shifts_jumps_and_the_first_row() {
    // The first line starts after 12 px.
    assert_eq!(line_offset(0, 5, px(100.), px(12.), px(1000.)), px(12.));
    assert_eq!(line_offset(17, 5, px(100.), px(12.), px(1000.)), px(312.));
    assert_eq!(line_offset(17, 5, px(100.), px(12.), px(200.)), px(200.));
    // Scrolled to a line's top, that line is the first on screen.
    assert_eq!(first_row(px(312.) - px(12.), px(100.), 5), 15);
    // Still inside the padding: the first line.
    assert_eq!(first_row(px(8.) - px(12.), px(100.), 5), 0);
}

#[test]
fn magnification_falls_off_smoothly_with_distance() {
    assert_eq!(magnification(0.), 1.);
    assert!((magnification(1.5) - 0.5).abs() < 1e-6);
    assert_eq!(magnification(3.), 0.);
    assert_eq!(magnification(10.), 0.);
    assert_eq!(magnification(-1.), magnification(1.));
    assert!(magnification(0.5) > magnification(1.) && magnification(1.) > magnification(2.));
}

#[test]
fn labels_are_formatted_for_reading() {
    assert_eq!(tick_label(&SortValue::Text("Abba".into())), "Abba");
    assert_eq!(tick_label(&SortValue::Year(1989)), "1989");
    assert_eq!(tick_label(&SortValue::Seconds(185)), "03:05");
    assert_eq!(tick_label(&SortValue::Seconds(3_725)), "1:02:05");
}
