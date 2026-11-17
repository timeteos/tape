use super::*;

#[test]
fn the_palette_top_is_where_a_full_card_would_be_centered() {
    assert_eq!(palette_top(px(800.)), px(150.));
    assert_eq!(palette_top(px(1000.)), px(250.));
}

#[test]
fn a_short_window_keeps_a_margin_over_the_palette() {
    assert_eq!(palette_top(px(500.)), px(PALETTE_MARGIN));
    assert_eq!(palette_top(px(300.)), px(PALETTE_MARGIN));
}
