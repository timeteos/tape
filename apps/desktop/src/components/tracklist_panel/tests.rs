use super::drag::{Swap, autoscroll_speed};
use super::{Layout, ROW_HEIGHT, TracklistItem};

const SAMPLE: Layout = Layout {
    total: 7,
    queue_start: 3,
    queue_len: 2,
    has_queue: true,
    has_next_header: true,
};

#[test]
fn index_of_is_inverse_of_item_at_with_queue_and_next() {
    assert_eq!(SAMPLE.item_count(), 9);
    for pos in 0..SAMPLE.total {
        let index = SAMPLE.index_of(pos).expect("position in range");
        assert!(matches!(SAMPLE.item_at(index), Some(TracklistItem::Row(p)) if p == pos));
    }
    assert_eq!(SAMPLE.index_of(SAMPLE.total), None);
}

#[test]
fn position_at_y_maps_headers_to_following_row() {
    assert_eq!(SAMPLE.position_at_y(3. * ROW_HEIGHT + 10.), Some(3));
    assert_eq!(SAMPLE.position_at_y(6. * ROW_HEIGHT + 10.), Some(5));
    assert_eq!(SAMPLE.position_at_y(100. * ROW_HEIGHT), Some(6));
    assert_eq!(SAMPLE.position_at_y(-20.), Some(0));
}

#[test]
fn drop_target_stays_on_same_side_of_head() {
    assert_eq!(SAMPLE.drop_target(Some(2), 0, 5), 1);
    assert_eq!(SAMPLE.drop_target(Some(2), 1, 2), 1);
    assert_eq!(SAMPLE.drop_target(Some(2), 4, 0), 3);
    assert_eq!(SAMPLE.drop_target(Some(2), 4, 2), 3);
    assert_eq!(SAMPLE.drop_target(Some(2), 4, 6), 6);
    assert_eq!(SAMPLE.drop_target(None, 0, 6), 6);
}

#[test]
fn swap_shown_position_exchanges_endpoints_only() {
    let swap = Swap { from: 1, to: 4 };
    assert_eq!(swap.shown_position(0), 0);
    assert_eq!(swap.shown_position(1), 4);
    assert_eq!(swap.shown_position(2), 2);
    assert_eq!(swap.shown_position(4), 1);
}

#[test]
fn autoscroll_only_triggers_near_edges() {
    assert!(autoscroll_speed(10., 400.) < 0.);
    assert_eq!(autoscroll_speed(200., 400.), 0.);
    assert!(autoscroll_speed(390., 400.) > 0.);
}
