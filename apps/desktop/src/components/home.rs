//! The home page: what was played, imported and tagged lately. Rows of
//! cards that fill the width, only whole lines of them; no shelf scrolls
//! sideways.

use chrono::{DateTime, Local};
use gpui::prelude::*;
use gpui::{Context, Div, MouseButton, canvas, div, px, rems};
use tape_app::{
    CatalogViewModel, DatedAlbumViewModel, HomeViewModel, Page, PlayedArtistViewModel, PlayedItem,
    PlayedViewModel, TagSelection, TagViewModel,
};

use crate::components::album_grid::{MIN_CARD_SIZE, album_card};
use crate::components::drag;
use crate::components::rail::{HIT_WIDTH, catalog_gutters};
use crate::components::ui::{artwork, card_caption, h_flex, icon, mono, picture_card, v_flex};
use crate::helpers::{time_ago, tracks_text};
use crate::icons::Icon;
use crate::root::{Surface, TapeRoot};
use crate::theme::theme;

const CARD_GAP: f32 = 12.;
/// A tag tile, at least this wide, and its thumbnail.
const TILE_WIDTH: f32 = 210.;
const TILE_HEIGHT: f32 = 48.;
const TILE_THUMBNAIL: f32 = 36.;

/// The lines each section shows at most.
const PLAYED_LINES: usize = 2;
const ADDED_LINES: usize = 2;
const FORGOTTEN_LINES: usize = 1;
const TAG_LINES: usize = 2;

/// How a section lays its items out: `columns` per line, each `item_width`
/// wide so that a full line fills the width, `lines` lines at most.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Grid {
    columns: usize,
    item_width: f32,
    lines: usize,
}

impl Grid {
    /// The grid for `width` pixels of items at least `min` wide.
    fn new(width: f32, min: f32, lines: usize) -> Self {
        let columns = (((width + CARD_GAP) / (min + CARD_GAP)).floor() as usize).max(1);
        let item_width = (width - CARD_GAP * (columns - 1) as f32) / columns as f32;
        Self {
            columns,
            item_width,
            lines,
        }
    }

    /// How many items fit in the lines.
    fn capacity(self) -> usize {
        self.columns * self.lines
    }
}

impl TapeRoot {
    pub(crate) fn render_home(&self, cx: &mut Context<Self>) -> gpui::AnyElement {
        let CatalogViewModel::Home(home) = &self.catalog_view else {
            return div().into_any_element();
        };
        let now = Local::now();
        // The scroll area's width of the last frame: stale on the first
        // frame and after a resize, which the canvas below sees and fixes.
        let scroll_width = f32::from(self.scroll.home.bounds().size.width);
        let width = (scroll_width - 2. * f32::from(HIT_WIDTH)).max(MIN_CARD_SIZE);
        let card_grid = |lines| Grid::new(width, MIN_CARD_SIZE, lines);
        let catalog = self.surfaces.id(Surface::Catalog);
        // A section without an item is not drawn.
        let sections = [
            self.home_played(home, card_grid(PLAYED_LINES), now, cx),
            self.home_albums(
                "RECENTLY IMPORTED",
                "home-added",
                &home.added,
                card_grid(ADDED_LINES),
                now,
                cx,
            ),
            self.home_albums(
                "NOT PLAYED IN A WHILE",
                "home-forgotten",
                &home.forgotten,
                card_grid(FORGOTTEN_LINES),
                now,
                cx,
            ),
            self.home_tags(home, Grid::new(width, TILE_WIDTH, TAG_LINES), cx),
        ];
        v_flex()
            .flex_1()
            .relative()
            .overflow_hidden()
            .child(
                div()
                    .id("home-scroll")
                    .size_full()
                    .overflow_y_scroll()
                    .track_scroll(&self.scroll.home)
                    .child(
                        catalog_gutters(v_flex().w_full())
                            .py(px(16.))
                            .gap(px(28.))
                            .children(sections.into_iter().flatten()),
                    ),
            )
            // Beside the scroll area, as wide: inside it, it would add its
            // height to what scrolls.
            .child(
                canvas(
                    |_, _, _| {},
                    move |bounds, _, window, _| {
                        // The render used another width (the catalog was
                        // resized): render the catalog again with this one,
                        // which is then the last frame's. A notify while
                        // drawing is dropped, so it waits for the next frame.
                        if (f32::from(bounds.size.width) - scroll_width).abs() > 0.5 {
                            window.on_next_frame(move |_, cx| cx.notify(catalog));
                        }
                    },
                )
                .absolute()
                .top_0()
                .left_0()
                .size_full(),
            )
            .into_any_element()
    }

    fn home_played(
        &self,
        home: &HomeViewModel,
        grid: Grid,
        now: DateTime<Local>,
        cx: &mut Context<Self>,
    ) -> Option<gpui::AnyElement> {
        let root = cx.entity().clone();
        let panel_page = self.side_panel_page();
        let cards = home
            .played
            .iter()
            .take(grid.capacity())
            .enumerate()
            .map(|(index, played)| {
                let PlayedViewModel { at_ms, item } = played;
                let ago = time_ago(*at_ms, now);
                match item {
                    PlayedItem::Album(album) => album_card(
                        ("home-played", index),
                        album,
                        Some(ago),
                        square(grid.item_width),
                        panel_page == Some(Page::Album(album.id.clone())),
                        &root,
                    )
                    .w(px(grid.item_width))
                    .into_any_element(),
                    PlayedItem::Artist(artist) => artist_card(
                        index,
                        artist,
                        ago,
                        grid,
                        panel_page == Some(Page::Artist(artist.id.clone())),
                        cx,
                    ),
                    PlayedItem::Tag(tag) => tag_card(("home-played", index), tag, ago, grid, cx),
                }
            })
            .collect();
        section("RECENTLY PLAYED", cards, grid)
    }

    /// A section of album cards, each labelled with how long ago its time was.
    fn home_albums(
        &self,
        heading: &'static str,
        id: &'static str,
        albums: &[DatedAlbumViewModel],
        grid: Grid,
        now: DateTime<Local>,
        cx: &mut Context<Self>,
    ) -> Option<gpui::AnyElement> {
        let root = cx.entity().clone();
        let panel_page = self.side_panel_page();
        let cards = albums
            .iter()
            .take(grid.capacity())
            .enumerate()
            .map(|(index, DatedAlbumViewModel { at_ms, album })| {
                let ago = time_ago(*at_ms, now);
                album_card(
                    (id, index),
                    album,
                    Some(ago),
                    square(grid.item_width),
                    panel_page == Some(Page::Album(album.id.clone())),
                    &root,
                )
                .w(px(grid.item_width))
                .into_any_element()
            })
            .collect();
        section(heading, cards, grid)
    }

    fn home_tags(
        &self,
        home: &HomeViewModel,
        grid: Grid,
        cx: &mut Context<Self>,
    ) -> Option<gpui::AnyElement> {
        let t = theme();
        let tiles = home
            .tags
            .iter()
            .take(grid.capacity())
            .enumerate()
            .map(|(index, tag)| {
                let thumbnail = tag_picture(tag, || {
                    div()
                        .w(px(TILE_THUMBNAIL))
                        .h(px(TILE_THUMBNAIL))
                        .flex_none()
                        .rounded_sm()
                        .text_sm()
                });
                let tile = h_flex()
                    .id(("home-tag", index))
                    .w(px(grid.item_width))
                    .h(px(TILE_HEIGHT))
                    .px(px(5.))
                    .gap(px(8.))
                    .bg(t.bg_surface)
                    .border_1()
                    .border_color(t.border)
                    .rounded_sm()
                    .cursor_pointer()
                    .hover(|style| style.bg(theme().ghost_hover))
                    .child(thumbnail)
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .child(
                                div()
                                    .truncate()
                                    .text_sm()
                                    .text_color(t.text_primary)
                                    .child(tag.name.clone()),
                            )
                            .child(
                                mono(div())
                                    .truncate()
                                    .text_xs()
                                    .text_color(t.text_muted)
                                    .child(tracks_text(tag.files.tracks as usize)),
                            ),
                    );
                with_tag_actions(tile, tag, cx).into_any_element()
            })
            .collect();
        section("RECENTLY UPDATED TAGS", tiles, grid)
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

/// What every tag card and tile does: a click selects just this tag, a
/// right click opens its menu, and tracks and albums are dropped on it.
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
    ago: String,
    grid: Grid,
    cx: &mut Context<TapeRoot>,
) -> gpui::AnyElement {
    let t = theme();
    let title = h_flex()
        .gap(px(2.))
        .child(mono(div()).flex_none().text_color(t.text_faint).child("#"))
        .child(div().min_w_0().truncate().child(tag.name.clone()));
    let card = picture_card(id, false)
        .w(px(grid.item_width))
        .child(tag_picture(tag, square(grid.item_width)))
        .child(card_caption(
            title,
            None,
            tracks_text(tag.files.tracks as usize),
            Some(ago),
        ));
    with_tag_actions(card, tag, cx).into_any_element()
}

fn artist_card(
    index: usize,
    artist: &PlayedArtistViewModel,
    ago: String,
    grid: Grid,
    selected: bool,
    cx: &mut Context<TapeRoot>,
) -> gpui::AnyElement {
    let t = theme();
    let id = artist.id.clone();
    let name = artist.name.clone();
    let frame = square(grid.item_width);
    let picture = match &artist.artwork {
        Some(cover) => artwork(Some(cover), gpui::ObjectFit::Cover, frame),
        None => empty_picture(frame(), icon(Icon::Person, 28., t.icon_muted)),
    };
    let subtitle = h_flex()
        .gap_1()
        .child(icon(Icon::Person, 12., t.icon_muted))
        .child("Artist");
    picture_card(("home-played", index), selected)
        .w(px(grid.item_width))
        .child(picture)
        .child(card_caption(artist.name.clone(), None, subtitle, Some(ago)))
        .on_click(cx.listener(move |this, _, _, cx| {
            this.open_detail(Page::Artist(id.clone()), &name, cx);
        }))
        .into_any_element()
}

/// A heading over `cards` in lines of `grid.columns`; nothing when there
/// are no cards.
fn section(
    heading: &'static str,
    cards: Vec<gpui::AnyElement>,
    grid: Grid,
) -> Option<gpui::AnyElement> {
    if cards.is_empty() {
        return None;
    }
    let t = theme();
    let mut lines = v_flex().gap(px(CARD_GAP));
    let mut cards = cards.into_iter().peekable();
    while cards.peek().is_some() {
        lines = lines.child(
            h_flex()
                .items_start()
                .gap(px(CARD_GAP))
                .children(cards.by_ref().take(grid.columns)),
        );
    }
    Some(
        v_flex()
            .gap(px(12.))
            .child(
                mono(div())
                    .pb(px(6.))
                    .border_b_1()
                    .border_color(t.border)
                    .text_size(rems(11. / 16.))
                    .text_color(t.text_faint)
                    .child(heading),
            )
            .child(lines)
            .into_any_element(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_full_line_fills_the_width() {
        // Four 180 cards and three gaps of 12 are 756.
        let grid = Grid::new(756., 180., 2);
        assert_eq!(
            (grid.columns, grid.item_width, grid.capacity()),
            (4, 180., 8)
        );
        // A little more room: the cards grow, still four.
        let grid = Grid::new(800., 180., 1);
        assert_eq!(grid.columns, 4);
        assert_eq!(grid.item_width * 4. + CARD_GAP * 3., 800.);
        // A little less: three.
        assert_eq!(Grid::new(755., 180., 1).columns, 3);
    }

    #[test]
    fn there_is_always_a_column() {
        let grid = Grid::new(100., 180., 2);
        assert_eq!((grid.columns, grid.item_width), (1, 100.));
    }
}
