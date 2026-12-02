//! The regions of the window, each drawn by its own cached view: the
//! sidebar, the header with the player bar, the catalog (with the side
//! panel) and the tracklist. `TapeRoot` keeps the state and the commands;
//! a surface only renders its region from it. GPUI reuses a cached view's
//! last drawing until the view is notified or its bounds change
//! (`Entity::cached`), so a scroll, a hover or the player's clock draws one
//! region again, not the window.
//!
//! A notify of the root reaches every surface (`TapeRoot::new` observes the
//! root), so no state change is missed. Frequent changes notify only the
//! surface they show in (`Surfaces::notify`), and GPUI itself notifies the
//! view an element is drawn in (scrolls, hovers, animations, images), which
//! is its surface. A surface notified draws the root again too, which only
//! lays the surfaces out.

use std::rc::Rc;

use gpui::prelude::*;
use gpui::{
    AnyElement, App, Context, Entity, EntityId, StyleRefinement, WeakEntity, Window, div, relative,
};
use tape_app::CatalogViewModel;

use super::TapeRoot;
use crate::components::selectable_text::selectable_text;
use crate::components::side_panel::DetailView;
use crate::components::track_row::TrackListInput;
use crate::components::ui::v_flex;
use crate::theme::theme;

/// A region of the window, drawn by its surface.
#[derive(Clone, Copy)]
pub(crate) enum Surface {
    Sidebar,
    PlayerBar,
    Catalog,
    Tracklist,
}

pub(crate) struct Surfaces {
    sidebar: Entity<SidebarSurface>,
    player_bar: Entity<PlayerBarSurface>,
    catalog: Entity<CatalogSurface>,
    tracklist: Entity<TracklistSurface>,
}

impl Surfaces {
    pub(super) fn new(cx: &mut Context<TapeRoot>) -> Self {
        let root = cx.weak_entity();
        Self {
            sidebar: cx.new(|_| SidebarSurface(root.clone())),
            player_bar: cx.new(|_| PlayerBarSurface(root.clone())),
            catalog: cx.new(|_| CatalogSurface {
                root: root.clone(),
                tracks: Rc::default(),
            }),
            tracklist: cx.new(|_| TracklistSurface(root)),
        }
    }

    pub(crate) fn id(&self, surface: Surface) -> EntityId {
        match surface {
            Surface::Sidebar => self.sidebar.entity_id(),
            Surface::PlayerBar => self.player_bar.entity_id(),
            Surface::Catalog => self.catalog.entity_id(),
            Surface::Tracklist => self.tracklist.entity_id(),
        }
    }

    /// Draw `surface` again, and none of the others.
    pub(crate) fn notify(&self, surface: Surface, cx: &mut App) {
        cx.notify(self.id(surface));
    }

    pub(super) fn notify_all(&self, cx: &mut App) {
        for surface in [
            Surface::Sidebar,
            Surface::PlayerBar,
            Surface::Catalog,
            Surface::Tracklist,
        ] {
            self.notify(surface, cx);
        }
    }

    /// The sidebar, `width` wide.
    pub(super) fn sidebar(&self, width: gpui::Pixels) -> impl IntoElement {
        self.sidebar.clone().cached(
            StyleRefinement::default()
                .w(width)
                .h_full()
                .flex_none()
                .flex_shrink_0(),
        )
    }

    /// The window header and, under it, the player bar: `height` in all.
    pub(super) fn player_bar(&self, height: gpui::Pixels) -> impl IntoElement {
        self.player_bar
            .clone()
            .cached(StyleRefinement::default().w_full().h(height).flex_none())
    }

    /// The catalog takes the width the panels leave.
    pub(super) fn catalog(&self) -> impl IntoElement {
        self.catalog.clone().cached(
            StyleRefinement::default()
                .flex_1()
                .flex_basis(relative(0.))
                .h_full(),
        )
    }

    pub(super) fn tracklist(&self) -> impl IntoElement {
        self.tracklist.clone().cached(
            StyleRefinement::default()
                .w(theme().panel_width)
                .h_full()
                .flex_none()
                .flex_shrink_0(),
        )
    }
}

/// Renders its region from the root, which outlives it.
fn render_root(
    root: &WeakEntity<TapeRoot>,
    cx: &mut App,
    render: impl FnOnce(&mut TapeRoot, &mut Context<TapeRoot>) -> AnyElement,
) -> AnyElement {
    root.update(cx, render)
        .unwrap_or_else(|_| div().into_any_element())
}

pub(crate) struct SidebarSurface(WeakEntity<TapeRoot>);

impl Render for SidebarSurface {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        render_root(&self.0, cx, |root, cx| root.render_filter_panel(cx))
    }
}

pub(crate) struct PlayerBarSurface(WeakEntity<TapeRoot>);

impl Render for PlayerBarSurface {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        render_root(&self.0, cx, |root, cx| {
            v_flex()
                .size_full()
                .child(root.render_window_header(window, cx))
                .when(root.top_panel_height().is_some(), |this| {
                    this.child(root.render_top_panel(cx))
                })
                .into_any_element()
        })
    }
}

pub(crate) struct CatalogSurface {
    root: WeakEntity<TapeRoot>,
    tracks: Rc<TrackListInput>,
}

impl Render for CatalogSurface {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        render_root(&self.root, cx, |root, cx| {
            root.render_catalog(window, self.tracks.clone(), cx)
        })
    }
}

pub(crate) struct TracklistSurface(WeakEntity<TapeRoot>);

impl Render for TracklistSurface {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        render_root(&self.0, cx, |root, cx| {
            root.render_tracklist_panel(window, cx)
        })
    }
}

impl TapeRoot {
    /// The catalog column (its header, the error, the listing, Home or a
    /// page, the sidebar's knob) and the side panel beside it.
    fn render_catalog(
        &self,
        window: &mut Window,
        tracks: Rc<TrackListInput>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let t = theme();
        let side_panel_full = self.is_side_panel_full_view();
        if side_panel_full
            || !matches!(&self.catalog_view, CatalogViewModel::Tracks(data) if data.window.metadata.total_count > 0)
        {
            tracks.clear();
        }
        let error = self.local_error.clone().or_else(|| {
            self.status_view
                .last_error
                .as_ref()
                .map(ToString::to_string)
        });
        let column = v_flex()
            .id("main-content")
            .capture_any_mouse_down(cx.listener(|this, _, _, cx| {
                // The panel's full view is the panel.
                if this.leave_selection_surface(!this.is_side_panel_full_view()) {
                    cx.notify();
                }
            }))
            .flex_1()
            .flex_basis(relative(0.))
            .relative()
            .overflow_hidden()
            .when(!side_panel_full, |this| {
                this.children(self.render_content_header(window, cx))
            })
            .when_some(error, |this, error| {
                this.child(
                    div()
                        .px(gpui::px(12.))
                        .py(gpui::px(8.))
                        .text_sm()
                        .text_color(t.text_error)
                        .child(selectable_text("catalog-error", error)),
                )
            })
            .child(match &self.catalog_view {
                _ if self.is_library_empty() => self.render_empty_library(cx),
                // In place of the listing, which stays as it is.
                _ if side_panel_full => self.render_side_panel_item(DetailView::FullPanel, cx),
                CatalogViewModel::Album { .. } => self.render_album_detail(cx),
                CatalogViewModel::Artist { .. } => self.render_artist_detail(cx),
                CatalogViewModel::Home(_) => self.render_home(cx),
                CatalogViewModel::Albums(_) => self.render_album_grid(cx),
                CatalogViewModel::Tracks(_) => self.render_track_list(tracks, cx),
                CatalogViewModel::Artists(_) => self.render_artist_list(cx),
            })
            // Over the content, in its left gutter.
            .child(self.render_sidebar_knob(cx));
        div()
            .size_full()
            .flex()
            .overflow_hidden()
            .child(column)
            .when_some(self.side_panel_width(window), |this, width| {
                this.child(self.render_side_panel(width, cx))
            })
            .into_any_element()
    }
}
