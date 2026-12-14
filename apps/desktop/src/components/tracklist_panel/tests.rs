use super::drag::autoscroll_speed;
use super::{Layout, Move, ROW_HEIGHT, Section, TracklistItem};

/// History 0..2, current 2, Queue 3..5, Next up 5..7.
const SAMPLE: Layout = Layout {
    total: 7,
    head: Some(2),
    queue_len: 2,
};

/// The list top of the row at `position`, in `layout`.
fn top(layout: Layout, position: usize) -> f32 {
    layout.content_y_of(position).unwrap()
}

#[test]
fn sections_show_under_their_headers() {
    let items: Vec<_> = (0..SAMPLE.item_count())
        .map(|index| SAMPLE.item_at(index).unwrap())
        .collect();
    use TracklistItem::{Header, Row};
    assert_eq!(
        items,
        [
            Header(Section::History, 2),
            Row(0),
            Row(1),
            Header(Section::Current, 1),
            Row(2),
            Header(Section::Queue, 2),
            Row(3),
            Row(4),
            Header(Section::Next, 2),
            Row(5),
            Row(6),
        ]
    );
    for position in 0..SAMPLE.total {
        let index = SAMPLE.index_of(position).unwrap();
        assert_eq!(SAMPLE.item_at(index), Some(Row(position)));
    }
    // Empty sections show no header.
    let bare = Layout::new(3, None, 0);
    assert_eq!(bare.item_count(), 4);
    assert_eq!(bare.item_at(0), Some(Header(Section::Next, 3)));
}

#[test]
fn position_at_y_maps_headers_to_following_row() {
    assert_eq!(SAMPLE.position_at_y(3. * ROW_HEIGHT + 10.), Some(2));
    assert_eq!(SAMPLE.position_at_y(8. * ROW_HEIGHT + 10.), Some(5));
    assert_eq!(SAMPLE.position_at_y(100. * ROW_HEIGHT), Some(6));
    assert_eq!(SAMPLE.position_at_y(-20.), Some(0));
}

#[test]
fn moves_follow_the_core_rules() {
    let step = |from, to, queued| Move { from, to, queued };
    // History into the Queue's end: the current entry closes up.
    assert_eq!(
        SAMPLE.moved(step(0, 4, true)),
        Some(Layout::new(7, Some(1), 3))
    );
    // Next up into History.
    assert_eq!(
        SAMPLE.moved(step(6, 0, false)),
        Some(Layout::new(7, Some(3), 2))
    );
    // In place across the Queue / Next up boundary.
    assert_eq!(
        SAMPLE.moved(step(5, 5, true)),
        Some(Layout::new(7, Some(2), 3))
    );
    assert_eq!(SAMPLE.moved(step(2, 4, false)), None, "the current entry");
    assert_eq!(
        SAMPLE.moved(step(0, 1, true)),
        None,
        "History is not queued"
    );
    assert_eq!(SAMPLE.moved(step(6, 3, false)), None, "inside the Queue");
    assert_eq!(SAMPLE.staying(3), step(3, 3, true));
    assert_eq!(SAMPLE.moved(SAMPLE.staying(6)), Some(SAMPLE));
}

#[test]
fn a_move_shows_each_entry_in_its_new_place() {
    let step = Move {
        from: 1,
        to: 4,
        queued: true,
    };
    let shown: Vec<_> = (0..7).map(|position| step.source_of(position)).collect();
    assert_eq!(shown, [0, 2, 3, 4, 1, 5, 6]);
    for source in 0..7 {
        assert_eq!(step.source_of(step.target_of(source)), source);
    }
}

#[test]
fn the_held_row_drops_where_its_place_is_nearest() {
    // Held where it is, it stays.
    assert_eq!(
        SAMPLE.drop_target(4, top(SAMPLE, 4)),
        Some(SAMPLE.staying(4))
    );
    // From Next up to the top of History.
    let to_history = SAMPLE.drop_target(6, 0.).unwrap();
    assert_eq!(
        to_history,
        Move {
            from: 6,
            to: 0,
            queued: false
        }
    );
    // From History past the current entry, into the Queue's start.
    let moved = Move {
        from: 0,
        to: 2,
        queued: true,
    };
    let layout = SAMPLE.moved(moved).unwrap();
    assert_eq!(SAMPLE.drop_target(0, top(layout, 2)), Some(moved));
    // Never on the current entry: just before it, or just after.
    let current = top(SAMPLE, 2);
    let target = SAMPLE.drop_target(6, current).unwrap();
    assert_ne!(SAMPLE.moved(target).unwrap().head, Some(target.to));
    // At the very end.
    assert_eq!(
        SAMPLE.drop_target(0, 100. * ROW_HEIGHT),
        Some(Move {
            from: 0,
            to: 6,
            queued: false
        })
    );
}

#[test]
fn held_in_place_at_the_start_of_next_up_starts_no_queue() {
    let layout = Layout::new(6, Some(2), 0);
    assert_eq!(
        layout.drop_target(3, top(layout, 3)),
        Some(layout.staying(3))
    );
}

#[test]
fn dropping_after_the_current_entry_with_no_queue_joins_next_up() {
    // History 0, current 1, Next up 2..4, no Queue.
    let layout = Layout::new(4, Some(1), 0);
    for from in [3, 0] {
        let first = Move {
            from,
            to: if from == 0 { 1 } else { 2 },
            queued: false,
        };
        let moved = layout.moved(first).unwrap();
        assert_eq!(moved.queue_len, 0);
        assert_eq!(layout.drop_target(from, top(moved, first.to)), Some(first));
    }
}

#[test]
fn the_queue_s_only_entry_held_in_place_stays_in_it() {
    let layout = Layout::new(4, Some(1), 1);
    assert_eq!(
        layout.drop_target(2, top(layout, 2)),
        Some(layout.staying(2))
    );
}

#[test]
fn shows_current_tells_whether_its_middle_is_in_view() {
    let height = ROW_HEIGHT * 3.;
    // The current row is list index 4.
    assert!(!SAMPLE.shows_current(0., height));
    assert!(SAMPLE.shows_current(-ROW_HEIGHT * 3., height));
    assert!(!SAMPLE.shows_current(-ROW_HEIGHT * 5., height));
    // Not measured yet, or nothing current: shown.
    assert!(SAMPLE.shows_current(0., 0.));
    assert!(Layout::new(3, None, 0).shows_current(0., height));
}

#[test]
fn autoscroll_only_triggers_near_edges() {
    assert!(autoscroll_speed(10., 400.) < 0.);
    assert_eq!(autoscroll_speed(200., 400.), 0.);
    assert!(autoscroll_speed(390., 400.) > 0.);
}
