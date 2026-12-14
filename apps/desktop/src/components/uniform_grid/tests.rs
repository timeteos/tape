use super::*;

fn sizing(max: Option<f32>) -> GridSizing {
    GridSizing {
        min_item_width: px(100.0),
        max_item_width: max.map(px),
        gap: px(10.0),
        item_extra_height: px(20.0),
        inset: px(0.0),
    }
}

#[test]
fn an_inset_narrows_the_grid_and_shifts_its_columns() {
    // 20 on each side of 380 leaves 340: as without an inset in 340, but
    // the first column starts 20 in.
    let inset = GridSizing {
        inset: px(20.0),
        ..sizing(Some(120.0))
    };
    let m = inset.metrics(px(380.0), 7);
    let plain = sizing(Some(120.0)).metrics(px(340.0), 7);
    assert_eq!(m.columns, plain.columns);
    assert_eq!(m.item_width, plain.item_width);
    assert_eq!(m.offset_x, px(20.0));
}

#[test]
fn items_fill_the_row_below_the_max() {
    // 3 columns of 100 fit in 340; they grow to (340 - 2*10) / 3.
    let m = sizing(Some(120.0)).metrics(px(340.0), 7);
    assert_eq!(m.columns, 3);
    assert_eq!(m.item_width, px(320.0 / 3.0));
    assert_eq!(m.offset_x, px(0.0));
    assert_eq!(m.row_count, 3);
}

#[test]
fn items_stop_at_the_max_and_the_grid_is_centered() {
    // 3 columns would grow to ~123: capped at 110, gaps stay 10, and
    // the 30 left over is split on both sides.
    let m = sizing(Some(110.0)).metrics(px(380.0), 3);
    assert_eq!(m.columns, 3);
    assert_eq!(m.item_width, px(110.0));
    assert_eq!(m.offset_x, px(15.0));
    assert_eq!(m.item_height, px(130.0));
}

#[test]
fn without_a_max_items_always_fill() {
    let m = sizing(None).metrics(px(380.0), 3);
    assert_eq!(m.item_width, px(360.0 / 3.0));
    assert_eq!(m.offset_x, px(0.0));
}

#[test]
fn a_max_below_the_min_is_ignored() {
    let m = sizing(Some(50.0)).metrics(px(340.0), 3);
    assert_eq!(m.item_width, px(100.0));
}
