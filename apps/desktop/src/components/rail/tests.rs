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
    assert_eq!(tick_label(&SortValue::Bytes(34_200_000)), "34.2 MB");
}

#[test]
fn rail_jumps_set_top_for_first_tick_and_item_anchor_for_others() {
    let scroll = AnchoredScrollHandle::default();
    let jump = Jump {
        scroll: scroll.clone(),
        step: 5,
        total: 100,
        ticks: 20,
    };

    let state = RailState::default();

    jump.to(px(100.), px(200.), &state);
    assert_eq!(
        scroll.current_anchor(),
        ScrollAnchor::Item {
            index: 50,
            line_fraction: 0.,
        }
    );
    assert_eq!(scroll.first_visible(), 50);

    jump.to(px(0.), px(200.), &state);
    assert_eq!(scroll.current_anchor(), ScrollAnchor::Top(px(0.)));
    assert_eq!(scroll.first_visible(), 0);
}

#[test]
fn a_scrub_jumps_again_only_to_another_tick() {
    let scroll = AnchoredScrollHandle::default();
    let jump = Jump {
        scroll: scroll.clone(),
        step: 5,
        total: 100,
        ticks: 20,
    };
    let state = RailState::default();

    jump.to(px(100.), px(200.), &state);
    // The listing scrolls on its own; the pointer stays on the same tick.
    scroll.jump_to(ScrollAnchor::Top(px(0.)));
    jump.to(px(101.), px(200.), &state);
    assert_eq!(scroll.current_anchor(), ScrollAnchor::Top(px(0.)));

    jump.to(px(110.), px(200.), &state);
    assert_eq!(scroll.first_visible(), 55);
}

#[test]
fn hit_bounds_cover_the_top_and_bottom_ticks() {
    let rail = Bounds::new(point(px(10.), px(100.)), size(HIT_WIDTH, px(200.)));
    let hit = hit_bounds(rail);
    assert!(hit.contains(&point(px(15.), px(100.) - TICK_HEIGHT / 2.)));
    assert!(hit.contains(&point(px(15.), px(300.) + TICK_HEIGHT / 2.)));
    assert!(!hit.contains(&point(px(15.), px(100.) - HIT_PAD_Y - px(1.))));
}

#[test]
fn hover_revalidates_against_moved_rail_unless_scrubbing() {
    let hit = hit_bounds(Bounds::new(
        point(px(10.), px(100.)),
        size(HIT_WIDTH, px(200.)),
    ));
    // Rail moved away from the pointer: drop stale hover.
    assert_eq!(
        reconcile_hover(false, Some(px(150.)), point(px(500.), px(150.)), hit),
        None
    );
    // Pointer still over the resized rail: track its current y.
    assert_eq!(
        reconcile_hover(false, Some(px(150.)), point(px(15.), px(160.)), hit),
        Some(px(160.))
    );
    // Active scrub off the rail keeps its hover y.
    assert_eq!(
        reconcile_hover(true, Some(px(150.)), point(px(500.), px(150.)), hit),
        Some(px(150.))
    );
}

#[test]
fn rail_appears_only_when_listing_is_at_least_min_viewports_tall() {
    let viewport = px(400.);
    // Shorter than MIN_VIEWPORTS (3x): content = 400, 800, 1199 -> hidden.
    assert!(!enough_content(px(0.), viewport));
    assert!(!enough_content(px(400.), viewport));
    assert!(!enough_content(px(799.), viewport));
    // At and above MIN_VIEWPORTS (3x): content >= 1200 -> shown.
    assert!(enough_content(px(800.), viewport));
    assert!(enough_content(px(2000.), viewport));
    // Degenerate viewport -> hidden.
    assert!(!enough_content(px(1000.), px(0.)));
}
