//! The detail view beside the catalog, with its own scroll and resize state.

use std::collections::HashMap;

use gpui::prelude::*;
use gpui::{
    Context, CursorStyle, MouseButton, MouseDownEvent, Pixels, ScrollHandle, SharedString, Window,
    div, px,
};
use tape_app::{
    AppCommand, CatalogCommand, Detail, DetailViewModel, Entry, EntryId, Navigation,
    NavigationVersion, Page, StackId,
};

use crate::components::album_grid::{CARD_GAP, MIN_CARD_SIZE};
use crate::components::rail::HIT_WIDTH;
use crate::components::tooltip::Tooltip;
use crate::components::ui::{WindowCorners, ghost_icon_button, h_flex, v_flex};
use crate::icons::Icon;
use crate::root::TapeRoot;
use crate::theme::theme;

const MIN_WIDTH: f32 = 300.;
const MAX_WIDTH: f32 = 700.;
/// What the listing keeps beside the panel: two album columns, with their
/// gap, the grid's gutters and the panel's border.
fn listing_space() -> f32 {
    2. * MIN_CARD_SIZE + CARD_GAP + 2. * HIT_WIDTH.as_f32() + 1.
}
/// The room the panel needs to leave the full view, so that a window
/// resized around `MIN_WIDTH` does not flicker between the two.
const FULL_VIEW_LEAVE_WIDTH: f32 = 340.;

#[derive(Default)]
pub(crate) struct SidePanel {
    /// The Desktop stack's version last published: sent with Push.
    version: NavigationVersion,
    /// The Desktop stack, as published, bottom first.
    stack: Vec<Entry>,
    /// The entry Back just closed, until the stack changes again: its detail
    /// stays drawn until the uncovered entry's arrives.
    popped: Option<EntryId>,
    /// The last detail published: it stays until the next one arrives.
    published: Option<Detail>,
    /// One per entry whose detail arrived, kept while it is on the stack or
    /// drawn, so that Back finds the page as it was.
    scrolls: HashMap<EntryId, ScrollHandle>,
    pub(crate) width: Option<Pixels>,
    pub(crate) resize: Option<(Pixels, Pixels)>,
    /// The panel is drawn over the whole content, not beside the listing.
    full_view: bool,
}

impl SidePanel {
    /// The detail being drawn: the last published, while its entry is on the
    /// stack or was just closed (a closed panel, or one reopened on another
    /// page, never draws the old one).
    fn drawn(&self) -> Option<&Detail> {
        let detail = self.published.as_ref()?;
        let live = self.stack.iter().any(|entry| entry.id == detail.entry)
            || self.popped == Some(detail.entry);
        (!self.stack.is_empty() && live).then_some(detail)
    }

    /// The entries under the one drawn: those below it in the stack, or all
    /// of them if it was just closed; with none drawn, those under the top.
    fn under_drawn(&self) -> &[Entry] {
        let Some(detail) = self.drawn() else {
            return &self.stack[..self.stack.len().saturating_sub(1)];
        };
        match self.stack.iter().position(|entry| entry.id == detail.entry) {
            Some(drawn) => &self.stack[..drawn],
            None => &self.stack,
        }
    }

    /// The title of the entry Back goes to, from the one drawn.
    fn under_title(&self) -> Option<SharedString> {
        Some(self.under_drawn().last()?.title.clone().into())
    }

    /// The entry Back closes: the one drawn (one just closed stays drawn
    /// while the entry it uncovered loads, so a second Back does nothing),
    /// else the top (loading, or failed to load).
    fn back_entry(&self) -> Option<EntryId> {
        let drawn = self.drawn().map(|detail| detail.entry);
        drawn.or_else(|| self.stack.last().map(|entry| entry.id))
    }

    fn prune_scrolls(&mut self) {
        let drawn = self.drawn().map(|detail| detail.entry);
        let stack = &self.stack;
        self.scrolls
            .retain(|id, _| Some(*id) == drawn || stack.iter().any(|entry| entry.id == *id));
    }
}

impl TapeRoot {
    /// Opens the album or artist, named `title`, on top of the panel.
    pub(crate) fn open_detail(
        &mut self,
        page: Page,
        title: impl Into<String>,
        cx: &mut Context<Self>,
    ) {
        self.dispatch(AppCommand::Catalog(CatalogCommand::Push {
            version: self.side_panel.version,
            stack: StackId::Desktop,
            route: page.into(),
            title: title.into(),
            track: None,
        }));
        cx.notify();
    }

    /// Closes the entry drawn, which the user sees: the one under it shows
    /// again, or the panel closes. A second Back for the same page does
    /// nothing: the entry is gone.
    pub(crate) fn panel_back(&mut self, cx: &mut Context<Self>) {
        if let Some(entry) = self.side_panel.back_entry() {
            self.dispatch(AppCommand::Catalog(CatalogCommand::Close {
                stack: StackId::Desktop,
                entry,
            }));
        }
        cx.notify();
    }

    pub(crate) fn close_side_panel(&mut self, cx: &mut Context<Self>) {
        self.dispatch(AppCommand::Catalog(CatalogCommand::CloseAll(
            StackId::Desktop,
        )));
        cx.notify();
    }

    pub(crate) fn side_panel_page(&self) -> Option<Page> {
        self.published_side_panel().map(DetailViewModel::page)
    }

    /// The album or artist drawn, if the panel is.
    pub(crate) fn published_side_panel(&self) -> Option<&DetailViewModel> {
        self.side_panel.drawn().map(|detail| &detail.item)
    }

    pub(crate) fn navigation_arrived(&mut self, navigation: Navigation, cx: &mut Context<Self>) {
        let panel = &mut self.side_panel;
        panel.version = navigation.version(StackId::Desktop);
        let stack = navigation.stack(StackId::Desktop);
        let same = stack
            .iter()
            .map(|entry| entry.id)
            .eq(panel.stack.iter().map(|entry| entry.id));
        if !same {
            // Back: the entry now on top was already there; the detail drawn
            // stays if its entry was closed.
            let covered = |top: &Entry| panel.stack.iter().any(|entry| entry.id == top.id);
            let gone = |id: &EntryId| stack.iter().all(|entry| entry.id != *id);
            panel.popped = match stack.last() {
                Some(top) if covered(top) => panel.drawn().map(|d| d.entry).filter(gone),
                _ => None,
            };
        }
        panel.stack = stack.to_vec();
        panel.prune_scrolls();
        cx.notify();
    }

    pub(crate) fn detail_arrived(&mut self, detail: Option<Detail>, cx: &mut Context<Self>) {
        let shown = self.side_panel.published.as_ref();
        let item_changed = shown.map(|d| d.item.page()) != detail.as_ref().map(|d| d.item.page());
        if item_changed && detail.is_none() {
            self.side_panel.resize = None;
        }
        if item_changed
            || !shown
                .into_iter()
                .flat_map(|detail| detail.item.tracks())
                .map(|row| &row.id)
                .eq(detail
                    .iter()
                    .flat_map(|detail| detail.item.tracks())
                    .map(|row| &row.id))
        {
            self.leave_selection_surface(true);
        }
        if let Some(detail) = &detail {
            self.side_panel.scrolls.entry(detail.entry).or_default();
        }
        self.side_panel.published = detail;
        self.side_panel.prune_scrolls();
        cx.notify();
    }

    pub(crate) fn persisted_side_panel_width(&self) -> Pixels {
        px(self
            .preferred_side_panel_width()
            .clamp(MIN_WIDTH, MAX_WIDTH))
    }

    fn preferred_side_panel_width(&self) -> f32 {
        self.side_panel
            .width
            .map_or(f32::from(self.settings.side_panel_width), |width| {
                width.as_f32()
            })
    }

    /// The panel is drawn, beside Home or the listing, or over it: a detail
    /// of the Desktop stack (or the one just closed) is there to draw.
    pub(crate) fn has_side_panel(&self) -> bool {
        self.side_panel.drawn().is_some()
    }

    /// The Desktop stack has an entry, loaded or not: Back closes it.
    pub(crate) fn has_panel_pages(&self) -> bool {
        !self.side_panel.stack.is_empty()
    }

    pub(crate) fn is_side_panel_full_view(&self) -> bool {
        self.side_panel.full_view
    }

    /// Whether the selection is on screen: the listing's is not drawn
    /// under the full view.
    pub(crate) fn is_selection_visible(&self) -> bool {
        !self.selection.is_empty()
            && if self.selection.is_in_panel() {
                self.has_side_panel()
            } else {
                !self.side_panel.full_view
            }
    }

    /// What the panel can take, once the listing has its space.
    fn side_panel_room(&self, window: &Window) -> Option<f32> {
        if !self.has_panel_pages() {
            return None;
        }
        Some(self.catalog_width(window).as_f32() - listing_space())
    }

    pub(super) fn catalog_width(&self, window: &Window) -> Pixels {
        let sidebar = if self.is_filter_panel_open {
            self.sidebar_width()
        } else {
            px(0.)
        };
        let queue = if self.is_tracklist_panel_open {
            theme().panel_width
        } else {
            px(0.)
        };
        // Reserve room for the window's resize borders.
        window.viewport_size().width - sidebar - queue - px(12.)
    }

    /// Chooses between the panel beside the listing and the full view, once
    /// per render, before anything reads the width. Without the side panel
    /// setting, the panel is always in full view. It follows the stack, not
    /// the detail: a page waiting for its detail already covers the listing
    /// in full view.
    pub(crate) fn update_side_panel_layout(&mut self, window: &Window) {
        self.side_panel.full_view = self.has_panel_pages()
            && (!self.settings.side_panel
                || self
                    .side_panel_room(window)
                    .is_some_and(|room| is_full_view(self.side_panel.full_view, room)));
    }

    /// The width of the panel beside the listing, if it is drawn there.
    pub(crate) fn side_panel_width(&self, window: &Window) -> Option<Pixels> {
        if self.side_panel.full_view || !self.has_side_panel() {
            return None;
        }
        let room = self.side_panel_room(window)?;
        Some(panel_width(room, self.preferred_side_panel_width()))
    }

    /// The panel's item: `compact` beside the listing (its controls float
    /// over it, see `render_panel_controls`), else in full view under a bar,
    /// which is there even while the top has no detail (loading, or failed
    /// to load).
    pub(crate) fn render_side_panel_item(
        &self,
        compact: bool,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        let item = self.side_panel.drawn().map(|detail| {
            let scroll = (self.side_panel.scrolls.get(&detail.entry))
                .cloned()
                .unwrap_or_default();
            match &detail.item {
                DetailViewModel::Album(album) => self.render_album(album, &scroll, compact, cx),
                DetailViewModel::Artist(artist) => self.render_artist(artist, &scroll, compact, cx),
            }
        });
        if compact {
            return item.unwrap_or_else(|| div().into_any_element());
        }
        v_flex()
            .flex_1()
            .overflow_hidden()
            .child(self.render_panel_bar(cx))
            .children(item)
            .into_any_element()
    }

    /// The full view's bar: Back (the title of the item under the top, or
    /// out of the panel) at the left, Close at the right.
    fn render_panel_bar(&self, cx: &mut Context<Self>) -> gpui::AnyElement {
        let t = theme();
        let label = match self.side_panel.under_title() {
            Some(title) => format!("← {title}"),
            None => "← Back".to_owned(),
        };
        let back = div()
            .id("side-panel-back")
            .min_w_0()
            .truncate()
            .cursor_pointer()
            .text_sm()
            .text_color(t.accent)
            .hover(|style| style.text_color(theme().text_primary))
            .child(label)
            .on_click(cx.listener(|this, _, _, cx| this.panel_back(cx)));
        h_flex()
            .w_full()
            .flex_none()
            .h(px(36.))
            .gap_2()
            .px(HIT_WIDTH + px(12.))
            .child(back)
            .child(div().ml_auto().child(self.close_panel_button(cx)))
            .into_any_element()
    }

    /// Back (when an item is under the top) and Close, together at the top
    /// right of the panel beside the listing, so that the cover has the top
    /// left corner.
    fn render_panel_controls(&self, cx: &mut Context<Self>) -> gpui::AnyElement {
        let back = (!self.side_panel.under_drawn().is_empty()).then(|| {
            let tooltip = match self.side_panel.under_title() {
                Some(title) => format!("Back to {title}"),
                None => "Back".to_owned(),
            };
            div()
                .id("side-panel-back-control")
                .tooltip(Tooltip::builder(tooltip.into(), Vec::new()))
                .child(ghost_icon_button(
                    "side-panel-back",
                    Icon::ChevronLeft,
                    cx.listener(|this, _, _, cx| this.panel_back(cx)),
                ))
        });
        h_flex()
            .absolute()
            .top(px(8.))
            .right(px(8.))
            .gap(px(2.))
            .rounded_sm()
            .bg(theme().bg_panel)
            .children(back)
            .child(self.close_panel_button(cx))
            .into_any_element()
    }

    fn close_panel_button(&self, cx: &mut Context<Self>) -> gpui::AnyElement {
        div()
            .id("side-panel-close-control")
            .tooltip(Tooltip::builder("Close".into(), Vec::new()))
            .child(ghost_icon_button(
                "close-side-panel",
                Icon::Close,
                cx.listener(|this, _, _, cx| this.close_side_panel(cx)),
            ))
            .into_any_element()
    }

    pub(crate) fn render_side_panel(
        &self,
        width: Pixels,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        let t = theme();
        let resize_edge = div()
            .id("side-panel-resize")
            .absolute()
            .top_0()
            .bottom_0()
            .left_0()
            .w(px(4.))
            .cursor(CursorStyle::ResizeLeftRight)
            .hover(|style| style.bg(theme().border_modal))
            .when(self.side_panel.resize.is_some(), |edge| {
                edge.bg(t.border_modal)
            })
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, event: &MouseDownEvent, _, cx| {
                    cx.stop_propagation();
                    this.side_panel.resize = Some((event.position.x, width));
                    cx.notify();
                }),
            );

        v_flex()
            .id("side-panel")
            .relative()
            .w(width)
            .h_full()
            .flex_none()
            .overflow_hidden()
            .bg(t.bg_panel)
            .map(|panel| {
                WindowCorners::current().round_bottom(panel, false, !self.is_tracklist_panel_open)
            })
            .border_l_1()
            .border_color(t.border)
            .capture_any_mouse_down(cx.listener(|this, _, _, cx| {
                if this.leave_selection_surface(false) {
                    cx.notify();
                }
            }))
            .child(self.render_side_panel_item(true, cx))
            .child(self.render_panel_controls(cx))
            .child(resize_edge)
            .into_any_element()
    }
}

/// The panel's width, `room` being what it can take.
fn panel_width(room: f32, preferred: f32) -> Pixels {
    px(preferred.clamp(MIN_WIDTH, room.clamp(MIN_WIDTH, MAX_WIDTH)))
}

/// Whether the panel takes the whole content, given the `room` it could
/// have beside the listing. It enters below `MIN_WIDTH` and leaves from
/// `FULL_VIEW_LEAVE_WIDTH` only.
fn is_full_view(was_full: bool, room: f32) -> bool {
    room < if was_full {
        FULL_VIEW_LEAVE_WIDTH
    } else {
        MIN_WIDTH
    }
}

#[cfg(test)]
mod tests;
