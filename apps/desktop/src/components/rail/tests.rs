use super::*;

fn mark(row: usize, label: &str) -> SectionMark {
    SectionMark {
        row,
        label: label.into(),
    }
}

#[test]
fn a_row_is_its_share_of_the_rail_clamped_to_the_listing() {
    let height = px(200.);
    assert_eq!(row_at(px(0.), height, 100), 0);
    assert_eq!(row_at(px(100.), height, 100), 50);
    assert_eq!(row_at(px(199.), height, 100), 99);
    assert_eq!(row_at(px(-5.), height, 100), 0);
    assert_eq!(row_at(px(500.), height, 100), 99);
    assert_eq!(row_at(px(50.), height, 0), 0);
}

#[test]
fn dashes_too_close_to_the_one_before_are_left_out() {
    let marks = [mark(0, "A"), mark(2, "B"), mark(50, "C"), mark(51, "D")];
    // 100 rows on 200 pixels: two pixels a row.
    assert_eq!(dash_ys(&marks, 1, 100, px(200.)), [px(0.), px(100.)]);
    assert_eq!(
        dash_ys(&marks, 1, 100, px(2000.)),
        [px(0.), px(40.), px(1000.), px(1020.)]
    );
    assert!(dash_ys(&marks, 1, 0, px(200.)).is_empty());
}

#[test]
fn the_card_shows_the_exact_value_or_else_the_section() {
    let marks = [mark(0, "#"), mark(10, "B"), mark(30, "C")];
    let none = |_: usize| None;
    let known = |row: usize| (row == 12).then(|| "Blur".to_owned());
    assert_eq!(label_of(5, &marks, &none).as_deref(), Some("#"));
    assert_eq!(label_of(10, &marks, &none).as_deref(), Some("B"));
    assert_eq!(label_of(29, &marks, &none).as_deref(), Some("B"));
    assert_eq!(label_of(99, &marks, &none).as_deref(), Some("C"));
    assert_eq!(label_of(12, &marks, &known).as_deref(), Some("Blur"));
    assert_eq!(label_of(13, &marks, &known).as_deref(), Some("B"));
    assert_eq!(label_of(3, &[], &none), None);
}

#[test]
fn a_click_puts_its_row_at_the_top_without_scrolling_past_the_end() {
    // 100 rows of 10 pixels in a 200 pixel view: 800 pixels scroll.
    let (height, content, max) = (px(200.), px(1000.), px(800.));
    assert_eq!(click_offset(px(0.), height, 100, content, max), px(0.));
    assert_eq!(click_offset(px(100.), height, 100, content, max), px(500.));
    // The last rows cannot all go to the top.
    assert_eq!(click_offset(px(199.), height, 100, content, max), px(800.));
    assert_eq!(click_offset(px(400.), height, 100, content, max), px(800.));
    // A plain scrollbar goes to the same share of what scrolls.
    assert_eq!(click_offset(px(100.), height, 0, content, max), px(400.));
}

#[test]
fn a_grid_places_a_mark_at_its_line() {
    // 100 albums, 5 a line: 20 lines on 200 pixels. Album 49 is on line 9.
    let marks = [mark(0, "A"), mark(49, "B")];
    assert_eq!(dash_ys(&marks, 5, 20, px(200.)), [px(0.), px(90.)]);
}
