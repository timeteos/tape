//! The detail view beside the catalog, with its own scroll and resize state.

use gpui::prelude::*;
use gpui::{
    Context, CursorStyle, MouseButton, MouseDownEvent, Pixels, ScrollHandle, Window, div, px,
};
use tape_app::{AppCommand, CatalogCommand, CatalogViewModel, Page, PanelViewModel};

use crate::components::album_grid::{CARD_GAP, MIN_CARD_SIZE};
use crate::components::rail::HIT_WIDTH;
use crate::components::tooltip::Tooltip;
use crate::components::ui::{WindowCorners, ghost_icon_button, v_flex};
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

/// Where a catalog item is drawn.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum DetailView {
    /// The page, in place of the listing.
    Page,
    /// The side panel beside the listing.
    Panel,
    /// The panel's item with the page layout, in place of the listing: the
    /// window is too narrow for the panel beside it.
    FullPanel,
}

impl DetailView {
    /// The item is the panel's: its scroll, selection and editor are.
    pub(crate) fn in_panel(self) -> bool {
        self != Self::Page
    }

    /// The narrow layout, without the page's gutters and Back button.
    pub(crate) fn is_compact(self) -> bool {
        self == Self::Panel
    }
}

#[derive(Default)]
pub(crate) struct SidePanel {
    published: Option<PanelViewModel>,
    pub(crate) width: Option<Pixels>,
    pub(crate) resize: Option<(Pixels, Pixels)>,
    pub(crate) scroll: ScrollHandle,
    /// The panel is drawn over the whole content, not beside the listing.
    full_view: bool,
}

impl TapeRoot {
    pub(crate) fn open_detail(&mut self, page: Page, cx: &mut Context<Self>) {
        let command = if self.settings.side_panel {
            CatalogCommand::ShowInPanel(page)
        } else {
            match page {
                Page::Album(id) => CatalogCommand::OpenAlbum(id),
                Page::Artist(id) => CatalogCommand::OpenArtist(id),
            }
        };
        self.dispatch(AppCommand::Catalog(command));
        cx.notify();
    }

    pub(crate) fn close_side_panel(&mut self, cx: &mut Context<Self>) {
        self.dispatch(AppCommand::Catalog(CatalogCommand::HidePanel));
        cx.notify();
    }

    pub(crate) fn side_panel_page(&self) -> Option<Page> {
        self.published_side_panel().map(PanelViewModel::page)
    }

    pub(crate) fn published_side_panel(&self) -> Option<&PanelViewModel> {
        self.side_panel.published.as_ref()
    }

    pub(crate) fn panel_arrived(&mut self, panel: Option<PanelViewModel>, cx: &mut Context<Self>) {
        let item_changed = self.side_panel_page() != panel.as_ref().map(PanelViewModel::page);
        if item_changed {
            self.side_panel.scroll = ScrollHandle::new();
            if panel.is_none() {
                self.side_panel.resize = None;
            }
        }
        if item_changed
            || !self
                .side_panel
                .published
                .iter()
                .flat_map(PanelViewModel::tracks)
                .map(|row| &row.id)
                .eq(panel
                    .iter()
                    .flat_map(PanelViewModel::tracks)
                    .map(|row| &row.id))
        {
            self.leave_track_selection_surface(true);
        }
        self.side_panel.published = panel;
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

    /// The panel is shown, beside Home or the listing, or over it; not
    /// beside an album or artist page.
    pub(crate) fn has_side_panel(&self) -> bool {
        self.published_side_panel().is_some()
            && !matches!(
                self.catalog_view,
                CatalogViewModel::Album { .. } | CatalogViewModel::Artist { .. }
            )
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
        if !self.has_side_panel() {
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
    /// per render, before anything reads the width.
    pub(crate) fn update_side_panel_layout(&mut self, window: &Window) {
        self.side_panel.full_view = self
            .side_panel_room(window)
            .is_some_and(|room| is_full_view(self.side_panel.full_view, room));
    }

    /// The width of the panel beside the listing, if it is drawn there.
    pub(crate) fn side_panel_width(&self, window: &Window) -> Option<Pixels> {
        if self.side_panel.full_view {
            return None;
        }
        let room = self.side_panel_room(window)?;
        Some(panel_width(room, self.preferred_side_panel_width()))
    }

    /// The panel's item, drawn as `view`.
    pub(crate) fn render_side_panel_item(
        &self,
        view: DetailView,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        match self.published_side_panel() {
            Some(PanelViewModel::Album(album)) => self.render_album(album, view, cx),
            Some(PanelViewModel::Artist(artist)) => self.render_artist(artist, view, cx),
            None => div().into_any_element(),
        }
    }

    pub(crate) fn render_side_panel(
        &self,
        width: Pixels,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        let t = theme();
        let close = div()
            .id("side-panel-close-control")
            .absolute()
            .top(px(8.))
            .right(px(8.))
            .rounded_sm()
            .bg(t.bg_panel)
            .tooltip(Tooltip::builder("Close side panel".into(), Vec::new()))
            .child(ghost_icon_button(
                "close-side-panel",
                Icon::Close,
                cx.listener(|this, _, _, cx| this.close_side_panel(cx)),
            ));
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
                if this.leave_track_selection_surface(false) {
                    cx.notify();
                }
            }))
            .child(self.render_side_panel_item(DetailView::Panel, cx))
            .child(close)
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
