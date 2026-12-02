//! Album cards and the selectable empty-results message.

use std::cell::RefCell;
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use gpui::prelude::*;
use gpui::{Context, div, px, relative};
use tape_app::{
    AlbumRowViewModel, AlbumsViewModel, AppCommand, CatalogCommand, CatalogViewModel, Page,
    clicked_sort, default_album_sort,
};
use tape_core::AlbumSort;

use crate::components::downloads::collection_badge;
use crate::components::drag::{DragPreview, DraggedCollections};
use crate::components::rail::{HIT_WIDTH, Rail, catalog_gutters};
use crate::components::selectable_text::selectable_text;
use crate::components::sort_header::{sort_header_cell, sort_mark, sort_row};
use crate::components::track_list::artwork;
use crate::components::ui::{CARD_CAPTION_HEIGHT, card_caption, h_flex, picture_card, v_flex};
use crate::components::uniform_grid::uniform_grid;
use crate::root::{Selection, Surface, TapeRoot};
use crate::theme::theme;

/// Card widths, in logical pixels (GPUI `px` already includes the display
/// scale factor, so these are points, not device pixels). Cards grow from
/// the min to fill a row, stop at the max, and the grid is then centered.
pub(crate) const MIN_CARD_SIZE: f32 = 180.0;
const MAX_CARD_SIZE: f32 = 220.0;
pub(crate) const CARD_GAP: f32 = 12.0;
const GRID_PADDING_Y: f32 = 12.0;

impl TapeRoot {
    fn album_data(&self) -> Option<&AlbumsViewModel> {
        match &self.catalog_view {
            CatalogViewModel::Albums(data) => Some(data),
            _ => None,
        }
    }

    /// The albums' sort keys, where the track list has its column header.
    fn render_album_sort_row(&self, cx: &mut Context<Self>) -> gpui::AnyElement {
        let (sort, version) = match self.album_data() {
            Some(data) => (data.sort, Some(data.window.metadata.version)),
            None => (default_album_sort(), None),
        };

        let row = sort_row().gap(px(14.)).children(
            [AlbumSort::Title, AlbumSort::Artist, AlbumSort::Year]
                .into_iter()
                .enumerate()
                .map(|(index, key)| {
                    let next = clicked_sort(&sort, key);
                    sort_header_cell(
                        ("album-sort", index),
                        album_sort_label(key),
                        sort_mark(&sort, key),
                        cx.listener(move |this, _, _, cx| {
                            if let Some(version) = version {
                                this.dispatch(AppCommand::Catalog(CatalogCommand::SortAlbums {
                                    version,
                                    first: next,
                                }));
                                cx.notify();
                            }
                        }),
                    )
                }),
        );
        catalog_gutters(div()).child(row).into_any_element()
    }

    pub(crate) fn render_album_grid(&self, cx: &mut Context<Self>) -> gpui::AnyElement {
        let t = theme();
        let Some(album_data) = self.album_data() else {
            return div().into_any_element();
        };

        if album_data.window.metadata.total_count == 0 {
            return h_flex()
                .flex_1()
                .p(px(12.))
                .justify_center()
                .text_color(t.text_muted)
                .child(selectable_text("album-grid-empty", "No albums found."))
                .into_any_element();
        }

        let albums = album_data.window.rows.clone();
        let loaded_from = album_data.window.metadata.visible_range.start;
        let entity = cx.entity().clone();
        let window_entity = entity.clone();
        let panel_page = self.side_panel_page();
        let selection = self.selection.clone();
        let scrubbing = self.rails.albums.is_scrubbing();
        let covers = self.album_covers.clone();
        let grid = uniform_grid(
            "album-grid",
            album_data.window.metadata.total_count,
            self.scroll.albums.clone(),
            move |index, _window, _cx| {
                let t = theme();
                // A card whose album is not loaded yet is an empty one.
                let Some(album) = index.checked_sub(loaded_from).and_then(|at| albums.get(at))
                else {
                    return v_flex()
                        .id(("album-card", index))
                        .size_full()
                        .bg(t.bg_surface)
                        .rounded_sm()
                        .into_any_element();
                };
                album_card(
                    ("album-card", index),
                    album,
                    album.year.map(|year| year.to_string()),
                    || div().w_full().flex_1().rounded_sm().text_xl(),
                    panel_page == Some(Page::Album(album.id.clone())),
                    Some(GridCard {
                        row: index,
                        selection: &selection,
                        draws_cover: covers.draws(album.artwork_path.as_deref(), scrubbing),
                    }),
                    &entity,
                )
                .size_full()
                .into_any_element()
            },
        )
        .on_visible_range(move |visible, _window, cx| {
            window_entity.update(cx, |this, _| this.request_rows(visible));
        })
        .min_item_width(px(MIN_CARD_SIZE))
        .max_item_width(px(MAX_CARD_SIZE))
        .item_extra_height(px(CARD_CAPTION_HEIGHT))
        .gap(px(CARD_GAP))
        .inset(HIT_WIDTH)
        .py(px(GRID_PADDING_Y));
        let rail = Rail {
            side: self.settings.rail_side,
            scroll: &self.scroll.albums,
            state: &self.rails.albums,
            notify_id: self.surfaces.id(Surface::Catalog),
            rail: &album_data.window.metadata.rail,
            total: album_data.window.metadata.total_count,
        }
        .render();

        // No bottom padding: the grid scrolls down to the window's edge, and
        // its own padding spaces the last row.
        v_flex()
            .flex_1()
            .flex_basis(relative(0.))
            .min_h_0()
            .overflow_hidden()
            .child(self.render_album_sort_row(cx))
            .child(
                // The grid fills its parent's height: give it the space left
                // under the sort row, not the whole column.
                div()
                    .flex_1()
                    .flex_basis(relative(0.))
                    .min_h_0()
                    .relative()
                    .child(grid)
                    .child(rail),
            )
            .into_any_element()
    }
}

/// The covers the album grid has asked for, which GPUI then keeps decoded,
/// up to [`WarmCovers::MAX`] (then forgotten all at once). While the rail
/// scrubs, the grid draws only these: a frame of a scrub is soon replaced,
/// and a cover first asked for in it would be decoded for nothing.
#[derive(Clone, Default)]
pub(crate) struct WarmCovers(Rc<RefCell<HashSet<PathBuf>>>);

impl WarmCovers {
    const MAX: usize = 2_048;

    /// Whether a card draws the cover at `path`, during a scrub or not; a
    /// cover drawn is remembered.
    fn draws(&self, path: Option<&Path>, scrubbing: bool) -> bool {
        let Some(path) = path else {
            return true;
        };
        let mut covers = self.0.borrow_mut();
        if scrubbing {
            return covers.contains(path);
        }
        if !covers.contains(path) {
            if covers.len() >= Self::MAX {
                covers.clear();
            }
            covers.insert(path.to_owned());
        }
        true
    }
}

/// A card in the album grid.
pub(crate) struct GridCard<'a> {
    row: usize,
    selection: &'a Selection,
    /// False for an empty frame in place of the cover (see [`WarmCovers`]).
    draws_cover: bool,
}

/// An album's card: its cover in `frame`, its title and artist, and `label`
/// at the right of the artist. A click opens the album, a right click opens
/// its menu, and it can be dragged onto a tag. In the grid (`grid`) a
/// Ctrl/Cmd- or Shift-click selects it, and the menu and the drag take the
/// selection it is part of. The caller sizes it; it is built outside the
/// root's context, so it takes the `root`.
pub(crate) fn album_card(
    id: impl Into<gpui::ElementId>,
    album: &AlbumRowViewModel,
    label: Option<String>,
    frame: impl Fn() -> gpui::Div + Clone + 'static,
    in_panel: bool,
    grid: Option<GridCard>,
    root: &gpui::Entity<TapeRoot>,
) -> gpui::Stateful<gpui::Div> {
    let page = Page::Album(album.id.clone());
    let selection = grid
        .as_ref()
        .map_or(&Selection::None, |grid| grid.selection);
    let row = grid.as_ref().map(|grid| grid.row);
    let draws_cover = grid.as_ref().is_none_or(|grid| grid.draws_cover);
    let dragged = DraggedCollections::of(selection, &page, &album.title);
    let open_menu = TapeRoot::collection_context_menu_opener(
        page.clone(),
        &album.title,
        album.files,
        root.clone(),
    );
    let root = root.clone();
    let cover = if draws_cover {
        artwork(album.artwork_path.clone(), gpui::ObjectFit::Cover, frame)
    } else {
        frame().bg(theme().artwork_fallback_bg).into_any_element()
    };
    picture_card(id, in_panel || selection.contains(&page))
        .child(cover)
        .child(card_caption(
            album.title.clone(),
            collection_badge(&album.files),
            album.artist.clone(),
            label,
        ))
        .on_mouse_down(gpui::MouseButton::Right, open_menu)
        .on_drag(dragged, |dragged, _, _, cx| {
            DragPreview::new(&dragged.label, cx)
        })
        .on_click(move |event, _, cx| {
            root.update(cx, |this, cx| match row {
                Some(row) => this.collection_clicked(row, page.clone(), event.modifiers(), cx),
                None => this.open_detail(page.clone(), cx),
            });
        })
}

fn album_sort_label(key: AlbumSort) -> &'static str {
    match key {
        AlbumSort::Title => "Title",
        AlbumSort::ArtistName => "Album artist name",
        AlbumSort::Artist => "Artist",
        AlbumSort::Year => "Year",
    }
}
