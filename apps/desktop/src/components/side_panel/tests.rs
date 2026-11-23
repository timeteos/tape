use super::*;

#[test]
fn panel_width_uses_its_preferred_width_within_the_room() {
    assert_eq!(panel_width(1000., 200.), px(300.));
    assert_eq!(panel_width(1000., 420.), px(420.));
    assert_eq!(panel_width(1000., 900.), px(700.));
    assert_eq!(panel_width(350., 420.), px(350.));
    assert_eq!(panel_width(300., 420.), px(300.));
}

#[test]
fn full_view_starts_below_the_minimum_width_and_leaves_from_the_leave_width() {
    assert!(!is_full_view(false, 300.));
    assert!(is_full_view(false, 299.));
    assert!(is_full_view(true, 300.));
    assert!(is_full_view(true, 339.));
    assert!(!is_full_view(true, 340.));
}

#[test]
fn full_view_does_not_flicker_between_the_two_thresholds() {
    let mut full = false;
    let mut changes = 0;
    // Narrowing, then widening, one pixel at a time.
    for room in (250..=400).rev().chain(250..=400) {
        let next = is_full_view(full, room as f32);
        changes += usize::from(next != full);
        full = next;
    }
    assert_eq!(changes, 2);
}
