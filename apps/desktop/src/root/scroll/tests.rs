use super::*;
use gpui::{point, px, size};
use tape_app::{
    AlbumViewModel, AlbumsViewModel, CatalogVersion, ListingMetadata, ListingWindow, TagSelection,
    TracksViewModel, default_album_sort, default_track_sort,
};
use tape_core::TagId;

fn at(y: f32) -> Point<Pixels> {
    point(px(0.), px(y))
}

fn tracks(tags: Option<&[&str]>, local_only: bool) -> CatalogViewModel {
    let request = match tags {
        Some(ids) => RequestType::TagView(TagSelection::new(
            ids.iter().map(|id| TagId::from(*id)).collect(),
        )),
        None => RequestType::FullLibrary(GroupBy::Track),
    };
    let sort = default_track_sort();
    CatalogViewModel::Tracks(TracksViewModel {
        window: ListingWindow {
            metadata: ListingMetadata {
                request,
                local_only,
                ..Default::default()
            },
            ..Default::default()
        },
        sort,
    })
}

fn albums(local_only: bool) -> CatalogViewModel {
    let sort = default_album_sort();
    CatalogViewModel::Albums(AlbumsViewModel {
        window: ListingWindow {
            metadata: ListingMetadata {
                request: RequestType::FullLibrary(GroupBy::Album),
                local_only,
                ..Default::default()
            },
            ..Default::default()
        },
        sort,
        ..Default::default()
    })
}

fn album_page() -> CatalogViewModel {
    CatalogViewModel::Album {
        version: CatalogVersion::default(),
        album: AlbumViewModel {
            id: AlbumId::from("album"),
            name: String::new(),
            artist_name: String::new(),
            year: None,
            artwork_path: None,
            cover: None,
            files: Default::default(),
            tracks: Vec::new(),
            discs: Vec::new(),
        },
    }
}

fn list_geometry(row_height: f32) -> ScrollGeometry {
    ScrollGeometry {
        columns: 1,
        line_height: px(row_height),
        top_padding: px(0.),
    }
}

fn grid_geometry(columns: usize, stride: f32, top_padding: f32) -> ScrollGeometry {
    ScrollGeometry {
        columns,
        line_height: px(stride),
        top_padding: px(top_padding),
    }
}

fn sync_grid(
    handle: &AnchoredScrollHandle,
    external_y: f32,
    geometry: ScrollGeometry,
    items: usize,
    viewport_h: f32,
) -> Pixels {
    let rows = items.div_ceil(geometry.columns.max(1));
    let content_h = geometry.top_padding * 2. + geometry.line_height * rows as f32;
    handle.sync(
        px(external_y),
        geometry,
        items,
        size(px(800.), px(viewport_h)),
        size(px(800.), content_h),
    )
}

#[test]
fn a_tag_selection_keeps_its_own_position() {
    let mut scroll = ListingScroll::default();
    let geometry = list_geometry(40.);
    let library = tracks(None, false);
    let selected = tracks(Some(&["1"]), false);

    scroll.show(&library);
    sync_grid(&scroll.tracks, 0., geometry, 100, 400.);
    sync_grid(&scroll.tracks, -500., geometry, 100, 400.);

    scroll.show(&selected);
    assert_eq!(
        sync_grid(&scroll.tracks, -500., geometry, 100, 400.),
        px(0.)
    );
    sync_grid(&scroll.tracks, -80., geometry, 100, 400.);

    scroll.show(&library);
    assert_eq!(
        sync_grid(&scroll.tracks, -80., geometry, 100, 400.),
        px(-500.)
    );

    scroll.show(&selected);
    assert_eq!(
        sync_grid(&scroll.tracks, -500., geometry, 100, 400.),
        px(-80.)
    );
}

#[test]
fn another_listing_key_goes_to_the_top_and_new_rows_stay() {
    let mut scroll = ListingScroll::default();
    let geometry = list_geometry(40.);
    scroll.show(&tracks(None, false));
    sync_grid(&scroll.tracks, 0., geometry, 100, 400.);
    sync_grid(&scroll.tracks, -500., geometry, 100, 400.);

    // Same view: stays put.
    assert!(!scroll.show(&tracks(None, false)));
    assert_eq!(scroll.tracks.base_offset_y(), px(-500.));

    // Different view (sort or local_only changed): returns to the top.
    assert!(scroll.show(&tracks(None, true)));
    assert_eq!(
        sync_grid(&scroll.tracks, -500., geometry, 100, 400.),
        px(0.)
    );
}

#[test]
fn a_page_leaves_the_listing_where_it_was() {
    let mut scroll = ListingScroll::default();
    let geometry = grid_geometry(4, 240., 12.);
    scroll.show(&albums(false));
    sync_grid(&scroll.albums, 0., geometry, 200, 600.);
    sync_grid(&scroll.albums, -300., geometry, 200, 600.);

    scroll.show(&album_page());
    assert_eq!(scroll.page.offset(), at(0.));

    scroll.show(&albums(false));
    assert_eq!(
        sync_grid(&scroll.albums, -300., geometry, 200, 600.),
        px(-300.)
    );
}

#[test]
fn a_dormant_position_under_another_listing_key_is_dropped() {
    let mut scroll = ListingScroll::default();
    let geometry = list_geometry(40.);
    scroll.show(&tracks(None, false));
    sync_grid(&scroll.tracks, 0., geometry, 100, 400.);
    sync_grid(&scroll.tracks, -500., geometry, 100, 400.);

    scroll.show(&tracks(Some(&["1"]), false));
    scroll.show(&tracks(None, true));
    assert_eq!(
        sync_grid(&scroll.tracks, -500., geometry, 100, 400.),
        px(0.)
    );
}

#[test]
fn show_says_whether_the_rows_shown_changed() {
    let mut scroll = ListingScroll::default();
    let library = tracks(None, false);
    assert!(scroll.show(&library));
    assert!(!scroll.show(&library));
    assert!(scroll.show(&tracks(None, true)));
    assert!(scroll.show(&tracks(Some(&["1"]), true)));
    assert!(scroll.show(&album_page()));
    assert!(!scroll.show(&album_page()));
}

#[test]
fn growing_cards_within_same_column_count_keeps_top_item_pinned() {
    let handle = AnchoredScrollHandle::default();
    let narrow = grid_geometry(4, 240., 12.);
    let wide = grid_geometry(4, 280., 12.);

    // Scroll to row 10 (album 40) half-scrolled off the top.
    sync_grid(&handle, 0., narrow, 400, 600.);
    let start_y = -(12. + 10.5 * 240.);
    sync_grid(&handle, start_y, narrow, 400, 600.);
    assert_eq!(
        handle.current_anchor(),
        ScrollAnchor::Item {
            index: 40,
            line_fraction: 0.5
        }
    );

    // Cards grow taller during horizontal resize; no user scroll happened.
    let resized_y = sync_grid(&handle, start_y, wide, 400, 600.);
    assert_eq!(resized_y, px(-(12. + 10.5 * 280.)));
    assert_eq!(handle.first_visible(), 40);
}

#[test]
fn dragging_across_a_column_boundary_does_not_ratchet() {
    let handle = AnchoredScrollHandle::default();
    let cols5 = grid_geometry(5, 240., 12.);
    let cols4 = grid_geometry(4, 260., 12.);

    // Scroll to row 9 of 5 columns -> item 45.
    sync_grid(&handle, 0., cols5, 500, 600.);
    let y5 = -(12. + 9. * 240.);
    sync_grid(&handle, y5, cols5, 500, 600.);
    assert_eq!(handle.first_visible(), 45);

    // Shrink to 4 columns: item 45 sits in row 11 (items 44..48).
    let y4 = sync_grid(&handle, y5, cols4, 500, 600.);
    assert_eq!(y4, px(-(12. + 11. * 260.)));
    assert_eq!(handle.first_visible(), 44);

    // Widen back to 5 columns without scrolling: returns to row 9 (item 45),
    // not row 8 (item 40).
    let y5_again = sync_grid(&handle, f32::from(y4), cols5, 500, 600.);
    assert_eq!(y5_again, px(y5));
    assert_eq!(handle.first_visible(), 45);
}

#[test]
fn widening_at_the_bottom_clamps_reversibly_without_losing_anchor() {
    let handle = AnchoredScrollHandle::default();
    let cols3 = grid_geometry(3, 240., 12.);
    let cols6 = grid_geometry(6, 240., 12.);

    // 60 items: 20 rows in 3 cols (4824px), 10 rows in 6 cols (2424px).
    sync_grid(&handle, 0., cols3, 60, 600.);
    // Scroll to row 15 (item 45): y = -(12 + 15*240) = -3612.
    let y3 = -(12. + 15. * 240.);
    sync_grid(&handle, y3, cols3, 60, 600.);
    assert_eq!(handle.first_visible(), 45);

    // Widen to 6 cols: item 45 is row 7 (y = -1692), within max_offset (-1824).
    // Now make viewport tall enough to clamp (viewport = 1200 -> max_offset = -1224).
    let clamped = sync_grid(&handle, y3, cols6, 60, 1200.);
    assert_eq!(clamped, px(-1224.));

    // Narrow back to 3 cols and 600px viewport: original item 45 comes back.
    let restored = sync_grid(&handle, f32::from(clamped), cols3, 60, 600.);
    assert_eq!(restored, px(y3));
    assert_eq!(handle.first_visible(), 45);
}

#[test]
fn top_and_top_padding_round_trip_across_resizes() {
    let handle = AnchoredScrollHandle::default();
    let narrow = grid_geometry(4, 240., 12.);
    let wide = grid_geometry(4, 280., 12.);
    let narrower = grid_geometry(3, 200., 12.);

    // Offset 0 stays 0 across resizes (never jumps by top_padding).
    assert_eq!(sync_grid(&handle, 0., narrow, 100, 600.), px(0.));
    assert_eq!(sync_grid(&handle, 0., wide, 100, 600.), px(0.));
    assert_eq!(sync_grid(&handle, 0., narrower, 100, 600.), px(0.));

    // Scrolling 5px into the 12px top padding stays -5px across resizes.
    assert_eq!(sync_grid(&handle, -5., narrower, 100, 600.), px(-5.));
    assert_eq!(sync_grid(&handle, -5., wide, 100, 600.), px(-5.));
}

#[test]
fn same_frame_scroll_and_resize_derives_in_old_geometry_then_projects() {
    let handle = AnchoredScrollHandle::default();
    let cols4 = grid_geometry(4, 240., 12.);
    let cols5 = grid_geometry(5, 220., 12.);

    sync_grid(&handle, 0., cols4, 400, 600.);
    // User scrolls to row 10 (item 40) AND window resizes to 5 columns in the
    // same frame: item 40 lands at row 8 of 5 columns.
    let external_y = -(12. + 10. * 240.);
    let projected = sync_grid(&handle, external_y, cols5, 400, 600.);
    assert_eq!(projected, px(-(12. + 8. * 220.)));
    assert_eq!(handle.first_visible(), 40);
}

#[test]
fn shrinking_item_count_past_anchor_rebases_anchor() {
    let handle = AnchoredScrollHandle::default();
    let geometry = list_geometry(40.);

    sync_grid(&handle, 0., geometry, 100, 400.);
    sync_grid(&handle, -2000., geometry, 100, 400.); // item 50
    assert_eq!(handle.first_visible(), 50);

    // Data shrinks to 20 items (800px total -> max_offset = -400 -> item 10).
    let clamped = sync_grid(&handle, -2000., geometry, 20, 400.);
    assert_eq!(clamped, px(-400.));
    assert_eq!(handle.current_anchor().item_index(), 10);
}

#[test]
fn wheel_overshoot_at_bottom_does_not_corrupt_anchor_on_resize_or_navigation() {
    let handle = AnchoredScrollHandle::default();
    let geometry = list_geometry(20.);

    // 100 rows x 20px = 2000px in a 200px viewport -> last valid top row is 90 (-1800px).
    sync_grid(&handle, 0., geometry, 100, 200.);
    assert_eq!(sync_grid(&handle, -1800., geometry, 100, 200.), px(-1800.));
    assert_eq!(
        handle.current_anchor(),
        ScrollAnchor::Item {
            index: 90,
            line_fraction: 0.,
        }
    );

    // GPUI wheel handler adds another 40px past the bottom before prepaint.
    handle.base_handle().set_offset(at(-1840.));
    // Navigating before prepaint must not capture unreachable row 92.
    assert_eq!(
        handle.current_anchor(),
        ScrollAnchor::Item {
            index: 90,
            line_fraction: 0.,
        }
    );
    // Syncing the overshoot frame must also keep row 90.
    assert_eq!(sync_grid(&handle, -1840., geometry, 100, 200.), px(-1800.));
    // Shrinking the viewport height later must stay on row 90, not jump to row 92.
    assert_eq!(sync_grid(&handle, -1800., geometry, 100, 120.), px(-1800.));
    assert_eq!(handle.first_visible(), 90);
}

#[test]
fn first_visible_reflects_wheel_scroll_before_prepaint() {
    let handle = AnchoredScrollHandle::default();
    let geometry = list_geometry(40.);

    sync_grid(&handle, 0., geometry, 100, 400.);
    assert_eq!(handle.first_visible(), 0);

    // Wheel event moves the handle before the next prepaint runs; Rail::render
    // reads first_visible() during render and should see the new item immediately.
    handle.base_handle().set_offset(at(-800.));
    assert_eq!(handle.first_visible(), 20);
}

#[test]
fn rail_jump_near_bottom_clamps_first_visible_before_prepaint() {
    let handle = AnchoredScrollHandle::default();
    let geometry = list_geometry(20.);

    // 100 rows x 20px = 2000px in a 200px viewport -> last valid top row is 90.
    sync_grid(&handle, 0., geometry, 100, 200.);
    handle.jump_to(ScrollAnchor::Item {
        index: 95,
        line_fraction: 0.,
    });
    // Logical anchor preserves row 95, while rail's first_visible clamps to 90.
    assert_eq!(
        handle.current_anchor(),
        ScrollAnchor::Item {
            index: 95,
            line_fraction: 0.,
        }
    );
    assert_eq!(handle.first_visible(), 90);
}
