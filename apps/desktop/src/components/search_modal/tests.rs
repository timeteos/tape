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

#[test]
fn format_track_duration_formats_minutes_and_seconds() {
    assert_eq!(format_track_duration(0), None);
    assert_eq!(format_track_duration(65).as_deref(), Some("1:05"));
    assert_eq!(format_track_duration(234).as_deref(), Some("3:54"));
    assert_eq!(format_track_duration(6125).as_deref(), Some("102:05"));
}

#[test]
fn detail_joins_only_present_non_empty_parts() {
    assert_eq!(
        join_detail(&[Some("Björk"), Some("1995")]),
        " · Björk · 1995"
    );
    assert_eq!(join_detail(&[Some("Björk"), None]), " · Björk");
    assert_eq!(join_detail(&[Some(""), None]), "");
}
