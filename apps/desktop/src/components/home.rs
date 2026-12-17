//! The home page: what was played, imported and tagged lately. Each section
//! is a shelf of fixed-size cards that scrolls sideways.

use std::ops::Range;
use std::rc::Rc;

use chrono::{DateTime, Local};
use gpui::prelude::*;
use gpui::{
    AnyElement, App, AvailableSpace, Bounds, ContentMask, Context, Div, Element, ElementId,
    GlobalElementId, Hitbox, InspectorElementId, InteractiveElement, Interactivity, IntoElement,
    LayoutId, MouseButton, Overflow, Pixels, Rgba, ScrollHandle, StatefulInteractiveElement,
    Window, canvas, div, fill, linear_color_stop, linear_gradient, point, px, relative, rems, size,
};
use smallvec::SmallVec;
use tape_app::{
    CatalogViewModel, DatedAlbumViewModel, HomeViewModel, Page, PlayedArtistViewModel, PlayedItem,
    PlayedViewModel, TagSelection, TagViewModel,
};

use crate::components::album_grid::{CARD_GAP, MIN_CARD_SIZE, album_card};
use crate::components::drag;
use crate::components::rail::{HIT_WIDTH, catalog_gutters};
use crate::components::ui::{
    CARD_CAPTION_HEIGHT, WINDOW_ROUNDING, WindowCorners, artwork, card_caption, h_flex, icon, mono,
    picture_card, v_flex,
};
use crate::helpers::{time_ago, tracks_text};
use crate::icons::Icon;
use crate::root::TapeRoot;
use crate::theme::theme;

/// Height of the bottom fade over the scroll area when client-side rounded
/// corners pad Home away from the bottom window edge.
const BOTTOM_FADE_HEIGHT: Pixels = px(14.);
const BOTTOM_FADE_BANDS: usize = 7;

fn smootherstep(t: f32) -> f32 {
    t * t * t * (t * (6. * t - 15.) + 10.)
}

/// The rows each shelf has.
const PLAYED_ROWS: usize = 2;
const ADDED_ROWS: usize = 2;
const FORGOTTEN_ROWS: usize = 1;
const TAG_ROWS: usize = 1;

impl TapeRoot {
    pub(crate) fn render_home(&self, window: &Window, cx: &mut Context<Self>) -> gpui::AnyElement {
        let CatalogViewModel::Home(home) = &self.catalog_view else {
            return div().into_any_element();
        };
        let now = Local::now();
        // A section without an item is not drawn.
        let sections = [
            self.home_played(home, now, cx),
            self.home_tags(home, cx),
            self.home_albums(
                "RECENTLY IMPORTED",
                "home-added",
                ("home-added-shelf", &self.scroll.home_shelves.added),
                &home.added,
                ADDED_ROWS,
                now,
                cx,
            ),
            self.home_albums(
                "NOT PLAYED IN A WHILE",
                "home-forgotten",
                ("home-forgotten-shelf", &self.scroll.home_shelves.forgotten),
                &home.forgotten,
                FORGOTTEN_ROWS,
                now,
                cx,
            ),
        ];
        // Shelves run edge to edge so cards meet the right (and scrolled left)
        // border instead of stopping in a blank gutter. Under client-side
        // decorations without a panel covering a bottom corner, `round_bottom`
        // keeps scrolled content above the corner curve and a soft bottom fade
        // prevents an abrupt horizontal cutoff above the corner padding.
        let touches_left = !self.is_filter_panel_open;
        let touches_right =
            self.side_panel_width(window).is_none() && !self.is_tracklist_panel_open;
        let corners = WindowCorners::current();
        let has_bottom_corner = corners.has_bottom(touches_left, touches_right);
        v_flex()
            .flex_1()
            .min_h_0()
            .relative()
            .overflow_hidden()
            .map(|home| corners.round_bottom(home, touches_left, touches_right))
            .child(
                div()
                    .id("home-scroll")
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .overflow_y_scroll()
                    // A sideways swipe is for a shelf, not the page.
                    .restrict_scroll_to_axis()
                    .track_scroll(&self.scroll.home)
                    .child(
                        v_flex()
                            .w_full()
                            .py(px(16.))
                            .gap(px(28.))
                            .children(sections.into_iter().flatten()),
                    ),
            )
            .when(has_bottom_corner, |home| {
                let bg = theme().bg_base;
                home.child(
                    canvas(
                        |_, _, _| {},
                        move |bounds, (), window, _| {
                            for i in 0..BOTTOM_FADE_BANDS {
                                let u0 = i as f32 / BOTTOM_FADE_BANDS as f32;
                                let u1 = (i + 1) as f32 / BOTTOM_FADE_BANDS as f32;
                                let y0 = bounds.top() + bounds.size.height * u0;
                                let y1 = bounds.top() + bounds.size.height * u1;
                                let c0 = Rgba {
                                    a: bg.a * smootherstep(u0),
                                    ..bg
                                };
                                let c1 = Rgba {
                                    a: bg.a * smootherstep(u1),
                                    ..bg
                                };
                                window.paint_quad(fill(
                                    Bounds::new(
                                        point(bounds.left(), y0),
                                        size(bounds.size.width, y1 - y0),
                                    ),
                                    linear_gradient(
                                        180.,
                                        linear_color_stop(c0, 0.),
                                        linear_color_stop(c1, 1.),
                                    ),
                                ));
                            }
                        },
                    )
                    .absolute()
                    .left_0()
                    .right_0()
                    .bottom(WINDOW_ROUNDING)
                    .h(BOTTOM_FADE_HEIGHT),
                )
            })
            .into_any_element()
    }

    fn home_played(
        &self,
        home: &HomeViewModel,
        now: DateTime<Local>,
        cx: &mut Context<Self>,
    ) -> Option<gpui::AnyElement> {
        let root = cx.entity().clone();
        let panel_page = self.side_panel_page();
        let shelf = ("home-played-shelf", &self.scroll.home_shelves.played);
        section(
            "RECENTLY PLAYED",
            shelf,
            home.played.len(),
            PLAYED_ROWS,
            move |index, _window, cx| {
                let card_root = root.clone();
                let panel_page = panel_page.clone();
                root.update(cx, |this, cx| {
                    let CatalogViewModel::Home(home) = &this.catalog_view else {
                        return div().into_any_element();
                    };
                    let Some(PlayedViewModel { at_ms, item }) = home.played.get(index).cloned()
                    else {
                        return div().into_any_element();
                    };
                    let ago = time_ago(at_ms, now);
                    match &item {
                        PlayedItem::Album(album) => album_card(
                            ("home-played", index),
                            album,
                            home.availability.as_ref().map_or(album.files.local, |r| {
                                r.albums.get(&album.id).copied().unwrap_or_default()
                            }),
                            Some(ago),
                            square(MIN_CARD_SIZE),
                            panel_page == Some(Page::Album(album.id.clone())),
                            &card_root,
                        )
                        .w(px(MIN_CARD_SIZE))
                        .into_any_element(),
                        PlayedItem::Artist(artist) => artist_card(
                            index,
                            artist,
                            home.availability.as_ref().map_or(artist.files.local, |r| {
                                r.artists.get(&artist.id).copied().unwrap_or_default()
                            }),
                            ago,
                            panel_page == Some(Page::Artist(artist.id.clone())),
                            cx,
                        ),
                        PlayedItem::Tag(tag) => tag_card(
                            ("home-played", index),
                            tag,
                            this.remote_tag_count(&tag.id),
                            Some(ago),
                            cx,
                        ),
                    }
                })
            },
        )
    }

    /// A section of album cards, each labelled with how long ago its time was.
    /// `shelf` is the scroller's id, which keeps its offset across renders.
    #[allow(clippy::too_many_arguments)]
    fn home_albums(
        &self,
        heading: &'static str,
        id: &'static str,
        shelf: Shelf,
        albums: &[DatedAlbumViewModel],
        rows: usize,
        now: DateTime<Local>,
        cx: &mut Context<Self>,
    ) -> Option<gpui::AnyElement> {
        let root = cx.entity().clone();
        let panel_page = self.side_panel_page();
        let is_added = id == "home-added";
        section(
            heading,
            shelf,
            albums.len(),
            rows,
            move |index, _window, cx| {
                let card_root = root.clone();
                let panel_page = panel_page.clone();
                root.update(cx, |this, _cx| {
                    let CatalogViewModel::Home(home) = &this.catalog_view else {
                        return div().into_any_element();
                    };
                    let list = if is_added {
                        &home.added
                    } else {
                        &home.forgotten
                    };
                    let Some(DatedAlbumViewModel { at_ms, album }) = list.get(index) else {
                        return div().into_any_element();
                    };
                    let ago = time_ago(*at_ms, now);
                    album_card(
                        (id, index),
                        album,
                        home.availability.as_ref().map_or(album.files.local, |r| {
                            r.albums.get(&album.id).copied().unwrap_or_default()
                        }),
                        Some(ago),
                        square(MIN_CARD_SIZE),
                        panel_page == Some(Page::Album(album.id.clone())),
                        &card_root,
                    )
                    .w(px(MIN_CARD_SIZE))
                    .into_any_element()
                })
            },
        )
    }

    /// The tags have no date to show, so their cards have no time-ago.
    fn home_tags(&self, home: &HomeViewModel, cx: &mut Context<Self>) -> Option<gpui::AnyElement> {
        let root = cx.entity().clone();
        let shelf = ("home-tags-shelf", &self.scroll.home_shelves.tags);
        section(
            "RECENTLY UPDATED TAGS",
            shelf,
            home.tags.len(),
            TAG_ROWS,
            move |index, _window, cx| {
                root.update(cx, |this, cx| {
                    let CatalogViewModel::Home(home) = &this.catalog_view else {
                        return div().into_any_element();
                    };
                    let Some(tag) = home.tags.get(index).cloned() else {
                        return div().into_any_element();
                    };
                    tag_card(
                        ("home-tag", index),
                        &tag,
                        this.remote_tag_count(&tag.id),
                        None,
                        cx,
                    )
                })
            },
        )
    }
}

/// Makes the frame of a picture: a square of `size`.
fn square(size: f32) -> impl Fn() -> Div + Clone + 'static {
    move || {
        div()
            .w(px(size))
            .h(px(size))
            .flex_none()
            .rounded_sm()
            .text_xl()
    }
}

/// A picture's place when there is no picture: a box of the surface colour,
/// outlined, with `mark` at its center.
pub(super) fn empty_picture(frame: Div, mark: gpui::AnyElement) -> gpui::AnyElement {
    let t = theme();
    frame
        .flex()
        .items_center()
        .justify_center()
        .bg(t.bg_surface)
        .border_1()
        .border_color(t.border)
        .child(mark)
        .into_any_element()
}

/// The tag's image in `frame`; a box with a "#" without one.
fn tag_picture(tag: &TagViewModel, frame: impl Fn() -> Div + Clone + 'static) -> gpui::AnyElement {
    match &tag.artwork {
        Some(cover) => artwork(Some(cover), gpui::ObjectFit::Cover, frame),
        None => empty_picture(
            frame(),
            mono(div())
                .text_color(theme().text_faint)
                .child("#")
                .into_any_element(),
        ),
    }
}

/// What every tag card does: a click selects just this tag, a right click
/// opens its menu, and tracks and albums are dropped on it.
fn with_tag_actions(
    element: gpui::Stateful<Div>,
    tag: &TagViewModel,
    cx: &mut Context<TapeRoot>,
) -> gpui::Stateful<Div> {
    let id = tag.id.clone();
    let open_menu = TapeRoot::tag_context_menu_opener(tag, cx);
    let drop_id = tag.id.clone();
    let drag_id = tag.id.clone();
    let drag_name = tag.name.clone();
    let element = element
        .on_click(cx.listener(move |this, _, _, cx| {
            this.set_tag_filter(Some(TagSelection::new(vec![id.clone()])));
            cx.notify();
        }))
        .on_mouse_down(MouseButton::Right, open_menu);
    let element = drag::tag_drag_source(element, drag_id, drag_name.into(), cx);
    drag::tag_drop_target(element, drop_id, cx)
}

fn tag_card(
    id: (&'static str, usize),
    tag: &TagViewModel,
    reported: Option<u32>,
    ago: Option<String>,
    cx: &mut Context<TapeRoot>,
) -> gpui::AnyElement {
    let t = theme();
    let title = h_flex()
        .gap(px(2.))
        .child(mono(div()).flex_none().text_color(t.text_faint).child("#"))
        .child(div().min_w_0().truncate().child(tag.name.clone()));
    let card = picture_card(id, false)
        .w(px(MIN_CARD_SIZE))
        .child(tag_picture(tag, square(MIN_CARD_SIZE)))
        .child(card_caption(
            title,
            crate::components::downloads::collection_badge(
                reported.unwrap_or(tag.files.local),
                tag.files.tracks,
            ),
            tracks_text(tag.files.tracks as usize),
            ago,
        ));
    with_tag_actions(card, tag, cx).into_any_element()
}

fn artist_card(
    index: usize,
    artist: &PlayedArtistViewModel,
    available: u32,
    ago: String,
    selected: bool,
    cx: &mut Context<TapeRoot>,
) -> gpui::AnyElement {
    let t = theme();
    let id = artist.id.clone();
    let name = artist.name.clone();
    let frame = square(MIN_CARD_SIZE);
    let picture = match &artist.artwork {
        Some(cover) => artwork(Some(cover), gpui::ObjectFit::Cover, frame),
        None => empty_picture(frame(), icon(Icon::Person, 28., t.icon_muted)),
    };
    let subtitle = h_flex()
        .gap_1()
        .child(icon(Icon::Person, 12., t.icon_muted))
        .child("Artist");
    picture_card(("home-played", index), selected)
        .w(px(MIN_CARD_SIZE))
        .child(picture)
        .child(card_caption(
            artist.name.clone(),
            crate::components::downloads::collection_badge(available, artist.files.tracks),
            subtitle,
            Some(ago),
        ))
        .on_click(cx.listener(move |this, _, _, cx| {
            this.open_detail(Page::Artist(id.clone()), &name, cx);
        }))
        .into_any_element()
}

/// A heading over a sideways scrolling shelf of `cards`, filled column by
/// column so the first cards are at the left on every row; nothing when
/// there are no cards.
/// A shelf's element id and its scroll.
type Shelf<'a> = (&'static str, &'a ScrollHandle);

const CARD_HEIGHT: f32 = MIN_CARD_SIZE + CARD_CAPTION_HEIGHT;
const COL_STRIDE: f32 = MIN_CARD_SIZE + CARD_GAP;
const ROW_STRIDE: f32 = CARD_HEIGHT + CARD_GAP;
const SHELF_HALO_PAD: f32 = 4.;
/// Leading and trailing inset inside each full-bleed shelf so cards align with
/// the section heading at rest and at the end of the scroll range.
fn shelf_gutter() -> f32 {
    HIT_WIDTH.as_f32()
}

fn shelf_content_width(total_cols: usize) -> f32 {
    if total_cols == 0 {
        0.
    } else {
        shelf_gutter() * 2. + total_cols as f32 * MIN_CARD_SIZE + (total_cols - 1) as f32 * CARD_GAP
    }
}

fn shelf_height(rows: usize) -> f32 {
    let rows = rows.max(1);
    rows as f32 * CARD_HEIGHT + (rows - 1) as f32 * CARD_GAP
}

/// Columns visible for a live `viewport_width` and live GPUI `scroll_offset_x`
/// (`<= 0`), clamped to the scrollable range with one column of overscan on
/// each side.
fn visible_shelf_columns(
    viewport_width: f32,
    scroll_offset_x: f32,
    total_cols: usize,
) -> Range<usize> {
    if total_cols == 0 || viewport_width <= 0. {
        return 0..0;
    }
    let gutter = shelf_gutter();
    let content_width = shelf_content_width(total_cols);
    let max_scroll = (content_width - viewport_width).max(0.);
    let offset_x = (-scroll_offset_x).clamp(0., max_scroll);
    let start = (((offset_x - gutter).max(0.) / COL_STRIDE).floor() as usize)
        .saturating_sub(1)
        .min(total_cols);
    let end = (((offset_x + viewport_width - gutter).max(0.) / COL_STRIDE).ceil() as usize)
        .saturating_add(1)
        .min(total_cols);
    start..end
}

type ShelfRenderItem = Rc<dyn Fn(usize, &mut Window, &mut App) -> AnyElement>;

/// Horizontally scrolling Home shelf virtualized in `prepaint` against the
/// live viewport width and clamped scroll offset (and skipped when scrolled
/// offscreen vertically).
struct HomeShelf {
    total_items: usize,
    rows: usize,
    interactivity: Interactivity,
    render_item: ShelfRenderItem,
}

struct HomeShelfFrameState {
    items: SmallVec<[AnyElement; 24]>,
}

impl HomeShelf {
    fn new(
        id: impl Into<ElementId>,
        scroll: &ScrollHandle,
        total_items: usize,
        rows: usize,
        render_item: impl Fn(usize, &mut Window, &mut App) -> AnyElement + 'static,
    ) -> Self {
        let mut interactivity = Interactivity::new();
        interactivity.element_id = Some(id.into());
        interactivity.base_style.overflow.x = Some(Overflow::Scroll);

        let this = Self {
            total_items,
            rows: rows.max(1),
            interactivity,
            render_item: Rc::new(render_item),
        };
        let scroll_for_shift = scroll.clone();
        this.restrict_scroll_to_axis()
            .track_scroll(scroll)
            .on_scroll(move |event, window, cx| {
                // Shift and the wheel scroll the shelf, as in most apps:
                // X11 does not turn them into a sideways scroll. Wayland
                // and Windows do, and GPUI then scrolls the shelf itself.
                let delta = event.delta.pixel_delta(window.line_height());
                if !event.modifiers.shift || delta.x != px(0.) || delta.y == px(0.) {
                    return;
                }
                let offset = scroll_for_shift.offset();
                let x = (offset.x + delta.y).clamp(-scroll_for_shift.max_offset().x, px(0.));
                scroll_for_shift.set_offset(point(x, offset.y));
                cx.stop_propagation();
                window.refresh();
            })
    }

    fn shelf_mask(bounds: Bounds<Pixels>, window: &Window) -> ContentMask<Pixels> {
        let halo = Bounds::new(
            point(bounds.left(), bounds.top() - px(SHELF_HALO_PAD)),
            size(
                bounds.size.width,
                bounds.size.height + px(SHELF_HALO_PAD * 2.),
            ),
        );
        ContentMask {
            bounds: halo.intersect(&window.content_mask().bounds),
        }
    }
}

impl InteractiveElement for HomeShelf {
    fn interactivity(&mut self) -> &mut Interactivity {
        &mut self.interactivity
    }
}

impl StatefulInteractiveElement for HomeShelf {}

impl Element for HomeShelf {
    type RequestLayoutState = HomeShelfFrameState;
    type PrepaintState = Option<Hitbox>;

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        self.interactivity.source_location()
    }

    fn id(&self) -> Option<ElementId> {
        self.interactivity.element_id.clone()
    }

    fn request_layout(
        &mut self,
        id: Option<&GlobalElementId>,
        inspector_id: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        let height = px(shelf_height(self.rows));
        let layout_id = self.interactivity.request_layout(
            id,
            inspector_id,
            window,
            cx,
            |mut style, window, cx| {
                style.size.width = relative(1.).into();
                style.size.height = height.into();
                style.flex_shrink = 0.0;
                window.request_layout(style, [], cx)
            },
        );
        (
            layout_id,
            HomeShelfFrameState {
                items: SmallVec::new(),
            },
        )
    }

    fn prepaint(
        &mut self,
        id: Option<&GlobalElementId>,
        inspector_id: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        frame_state: &mut Self::RequestLayoutState,
        window: &mut Window,
        cx: &mut App,
    ) -> Self::PrepaintState {
        frame_state.items.clear();

        let rows = self.rows;
        let total_items = self.total_items;
        let total_cols = total_items.div_ceil(rows);
        let content_size = size(px(shelf_content_width(total_cols)), px(shelf_height(rows)));
        let render_item = self.render_item.clone();

        self.interactivity.prepaint(
            id,
            inspector_id,
            bounds,
            content_size,
            window,
            cx,
            move |_, scroll_offset, hitbox, window, cx| {
                let mask = Self::shelf_mask(bounds, window);
                if mask.bounds.is_empty() {
                    return hitbox;
                }
                let visible = visible_shelf_columns(
                    bounds.size.width.as_f32(),
                    scroll_offset.x.as_f32(),
                    total_cols,
                );
                if visible.is_empty() {
                    return hitbox;
                }
                let card_space = size(
                    AvailableSpace::Definite(px(MIN_CARD_SIZE)),
                    AvailableSpace::Definite(px(CARD_HEIGHT)),
                );
                window.with_content_mask(Some(mask), |window| {
                    let gutter = shelf_gutter();
                    for col in visible {
                        let x = bounds.origin.x
                            + scroll_offset.x
                            + px(gutter + COL_STRIDE * col as f32);
                        for row in 0..rows {
                            let index = col * rows + row;
                            if index >= total_items {
                                break;
                            }
                            let origin = point(x, bounds.origin.y + px(ROW_STRIDE * row as f32));
                            let mut item = (render_item)(index, window, cx);
                            item.layout_as_root(card_space, window, cx);
                            item.prepaint_at(origin, window, cx);
                            frame_state.items.push(item);
                        }
                    }
                });
                hitbox
            },
        )
    }

    fn paint(
        &mut self,
        id: Option<&GlobalElementId>,
        inspector_id: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        frame_state: &mut Self::RequestLayoutState,
        hitbox: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        self.interactivity.paint(
            id,
            inspector_id,
            bounds,
            hitbox.as_ref(),
            window,
            cx,
            |_, window, cx| {
                if frame_state.items.is_empty() {
                    return;
                }
                let mask = Self::shelf_mask(bounds, window);
                window.with_content_mask(Some(mask), |window| {
                    for item in &mut frame_state.items {
                        item.paint(window, cx);
                    }
                });
            },
        );
    }
}

fn section(
    heading: &'static str,
    (shelf_id, scroll): Shelf,
    total_items: usize,
    rows: usize,
    make_card: impl Fn(usize, &mut Window, &mut App) -> AnyElement + 'static,
) -> Option<gpui::AnyElement> {
    if total_items == 0 {
        return None;
    }
    let t = theme();
    Some(
        v_flex()
            .gap(px(12.))
            .child(
                catalog_gutters(div().w_full()).child(
                    mono(div())
                        .pb(px(6.))
                        .border_b_1()
                        .border_color(t.border)
                        .text_size(rems(11. / 16.))
                        .text_color(t.text_faint)
                        .child(heading),
                ),
            )
            .child(HomeShelf::new(
                shelf_id,
                scroll,
                total_items,
                rows,
                make_card,
            ))
            .into_any_element(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn visible_columns_cover_widened_viewport_immediately() {
        let total_cols = 12;
        // Narrow viewport (500px) at offset 0 shows cols 0..4 (with 1 col right overscan).
        let narrow = visible_shelf_columns(500., 0., total_cols);
        assert_eq!(narrow.start, 0);
        assert!(narrow.end >= 3);

        // Widening to 1400px immediately covers all newly visible columns (no blank tail).
        let wide = visible_shelf_columns(1400., 0., total_cols);
        assert_eq!(wide.start, 0);
        assert!(wide.end >= 8);
    }

    #[test]
    fn visible_columns_clamp_stale_scroll_offset_after_widening_or_shrink() {
        // 8 columns => content width = 2 * 20 + 8 * 180 + 7 * 12 = 1564px.
        // Scrolled far right (-1200px) when previously narrow; now widened to 1200px
        // where max scroll is 364px (cols 1..8 visible, plus left overscan).
        let cols = visible_shelf_columns(1200., -1200., 8);
        assert!(cols.start <= 1);
        assert_eq!(cols.end, 8);

        // If widened past all content (1600px > 1564px), offset clamps to 0 and all cols show.
        let all = visible_shelf_columns(1600., -1200., 8);
        assert_eq!(all, 0..8);
    }

    #[test]
    fn shelf_content_width_includes_leading_and_trailing_gutters() {
        let gutter = shelf_gutter();
        assert_eq!(shelf_content_width(0), 0.);
        assert_eq!(shelf_content_width(1), gutter * 2. + MIN_CARD_SIZE);
        assert_eq!(
            shelf_content_width(3),
            gutter * 2. + 3. * MIN_CARD_SIZE + 2. * CARD_GAP
        );
    }
}
