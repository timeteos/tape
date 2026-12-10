//! The home page: what was played, imported and tagged lately. Each section
//! is a shelf of fixed-size cards that scrolls sideways.

use chrono::{DateTime, Local};
use gpui::prelude::*;
use gpui::{Context, Div, MouseButton, ScrollHandle, div, point, px, rems};
use tape_app::{
    CatalogViewModel, DatedAlbumViewModel, HomeViewModel, Page, PlayedArtistViewModel, PlayedItem,
    PlayedViewModel, TagSelection, TagViewModel,
};

use crate::components::album_grid::{CARD_GAP, MIN_CARD_SIZE, album_card};
use crate::components::drag;
use crate::components::rail::catalog_gutters;
use crate::components::ui::{artwork, card_caption, h_flex, icon, mono, picture_card, v_flex};
use crate::helpers::{time_ago, tracks_text};
use crate::icons::Icon;
use crate::root::TapeRoot;
use crate::theme::theme;

/// The rows each shelf has.
const PLAYED_ROWS: usize = 2;
const ADDED_ROWS: usize = 2;
const FORGOTTEN_ROWS: usize = 1;
const TAG_ROWS: usize = 1;

impl TapeRoot {
    pub(crate) fn render_home(&self, cx: &mut Context<Self>) -> gpui::AnyElement {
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
        v_flex()
            .flex_1()
            .relative()
            .overflow_hidden()
            .child(
                div()
                    .id("home-scroll")
                    .size_full()
                    .overflow_y_scroll()
                    // A sideways swipe is for a shelf, not the page.
                    .restrict_scroll_to_axis()
                    .track_scroll(&self.scroll.home)
                    .child(
                        catalog_gutters(v_flex().w_full())
                            .py(px(16.))
                            .gap(px(28.))
                            .children(sections.into_iter().flatten()),
                    ),
            )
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
        let cards = home
            .played
            .iter()
            .enumerate()
            .map(|(index, played)| {
                let PlayedViewModel { at_ms, item } = played;
                let ago = time_ago(*at_ms, now);
                match item {
                    PlayedItem::Album(album) => album_card(
                        ("home-played", index),
                        album,
                        Some(ago),
                        square(MIN_CARD_SIZE),
                        panel_page == Some(Page::Album(album.id.clone())),
                        &root,
                    )
                    .w(px(MIN_CARD_SIZE))
                    .into_any_element(),
                    PlayedItem::Artist(artist) => artist_card(
                        index,
                        artist,
                        ago,
                        panel_page == Some(Page::Artist(artist.id.clone())),
                        cx,
                    ),
                    PlayedItem::Tag(tag) => tag_card(("home-played", index), tag, Some(ago), cx),
                }
            })
            .collect();
        let shelf = ("home-played-shelf", &self.scroll.home_shelves.played);
        section("RECENTLY PLAYED", shelf, cards, PLAYED_ROWS)
    }

    /// A section of album cards, each labelled with how long ago its time was.
    /// `shelf` is the scroller's id, which keeps its offset across renders.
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
        let cards = albums
            .iter()
            .enumerate()
            .map(|(index, DatedAlbumViewModel { at_ms, album })| {
                let ago = time_ago(*at_ms, now);
                album_card(
                    (id, index),
                    album,
                    Some(ago),
                    square(MIN_CARD_SIZE),
                    panel_page == Some(Page::Album(album.id.clone())),
                    &root,
                )
                .w(px(MIN_CARD_SIZE))
                .into_any_element()
            })
            .collect();
        section(heading, shelf, cards, rows)
    }

    /// The tags have no date to show, so their cards have no time-ago.
    fn home_tags(&self, home: &HomeViewModel, cx: &mut Context<Self>) -> Option<gpui::AnyElement> {
        let cards = home
            .tags
            .iter()
            .enumerate()
            .map(|(index, tag)| tag_card(("home-tag", index), tag, None, cx))
            .collect();
        let shelf = ("home-tags-shelf", &self.scroll.home_shelves.tags);
        section("RECENTLY UPDATED TAGS", shelf, cards, TAG_ROWS)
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
            None,
            tracks_text(tag.files.tracks as usize),
            ago,
        ));
    with_tag_actions(card, tag, cx).into_any_element()
}

fn artist_card(
    index: usize,
    artist: &PlayedArtistViewModel,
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
        .child(card_caption(artist.name.clone(), None, subtitle, Some(ago)))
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

fn section(
    heading: &'static str,
    (shelf_id, scroll): Shelf,
    cards: Vec<gpui::AnyElement>,
    rows: usize,
) -> Option<gpui::AnyElement> {
    if cards.is_empty() {
        return None;
    }
    let t = theme();
    // The columns are the scroller's own children: GPUI measures how far it
    // scrolls from its children, so a row between them would hide the overflow.
    let mut columns = Vec::new();
    let mut cards = cards.into_iter().peekable();
    while cards.peek().is_some() {
        columns.push(
            v_flex()
                .flex_none()
                .gap(px(CARD_GAP))
                .children(cards.by_ref().take(rows)),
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
            .child(
                // Only sideways: the wheel must still scroll the page.
                h_flex()
                    .id(shelf_id)
                    .w_full()
                    .items_start()
                    .gap(px(CARD_GAP))
                    .overflow_x_scroll()
                    .restrict_scroll_to_axis()
                    .track_scroll(scroll)
                    .on_scroll({
                        let scroll = scroll.clone();
                        // Shift and the wheel scroll the shelf, as in most apps:
                        // X11 does not turn them into a sideways scroll. Wayland
                        // and Windows do, and GPUI then scrolls the shelf itself.
                        move |event, window, cx| {
                            let delta = event.delta.pixel_delta(window.line_height());
                            if !event.modifiers.shift || delta.x != px(0.) || delta.y == px(0.) {
                                return;
                            }
                            let offset = scroll.offset();
                            let x = (offset.x + delta.y).clamp(-scroll.max_offset().x, px(0.));
                            scroll.set_offset(point(x, offset.y));
                            cx.stop_propagation();
                            window.refresh();
                        }
                    })
                    .children(columns),
            )
            .into_any_element(),
    )
}
