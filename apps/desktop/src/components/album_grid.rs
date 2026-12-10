//! Album cards and the selectable empty-results message.

use gpui::prelude::*;
use gpui::{Context, div, px, relative};
use tape_app::{
    AlbumRowViewModel, AlbumsViewModel, AppCommand, CatalogCommand, CatalogViewModel, Page,
    clicked_sort, default_album_sort,
};
use tape_core::AlbumSort;

use crate::components::album_card::{AlbumCardStyles, grid_album_card, scrub_album_card};
use crate::components::downloads::collection_badge;
use crate::components::drag::{DragPreview, DraggedCollections};
use crate::components::rail::{HIT_WIDTH, Rail, catalog_gutters};
use crate::components::selectable_text::selectable_text;
use crate::components::sort_header::{sort_header_cell, sort_mark, sort_row};
use crate::components::ui::{
    CARD_CAPTION_HEIGHT, artwork, card_caption, h_flex, picture_card, v_flex,
};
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

        let albums = album_data.window.clone();
        let entity = cx.entity().clone();
        let window_entity = entity.clone();
        let panel_page = self.side_panel_page();
        let selection = self.selection.clone();
        let styles: std::cell::OnceCell<std::sync::Arc<AlbumCardStyles>> =
            std::cell::OnceCell::new();
        let scrubbing = self.rails.albums.is_scrubbing();
        let grid = uniform_grid(
            "album-grid",
            album_data.window.metadata.total_count,
            self.scroll.albums.clone(),
            move |index, window, _cx| {
                let t = theme();
                // A card whose album is not loaded yet is an empty one.
                let Some(album) = albums.row_at(index) else {
                    return v_flex()
                        .id(("album-card", index))
                        .size_full()
                        .bg(t.bg_surface)
                        .rounded_sm()
                        .into_any_element();
                };
                let styles = styles
                    .get_or_init(|| std::sync::Arc::new(AlbumCardStyles::new(window)))
                    .clone();
                if scrubbing {
                    return scrub_album_card(album, styles);
                }
                let page = Page::Album(album.id.clone());
                let selected = panel_page.as_ref() == Some(&page) || selection.contains(&page);
                grid_album_card(index, album, selected, &selection, styles, &entity)
            },
        )
        .on_visible_range(move |visible, _window, cx| {
            window_entity.update(cx, |this, cx| this.request_rows(visible, cx));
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

/// An album's card (Home): its cover in `frame`, its title and artist, and
/// `label` at the right of the artist. A click opens the album, a right click
/// opens its menu, and it can be dragged onto a tag.
pub(crate) fn album_card(
    id: impl Into<gpui::ElementId>,
    album: &AlbumRowViewModel,
    label: Option<String>,
    frame: impl Fn() -> gpui::Div + Clone + 'static,
    in_panel: bool,
    root: &gpui::Entity<TapeRoot>,
) -> gpui::Stateful<gpui::Div> {
    let page = Page::Album(album.id.clone());
    let dragged = DraggedCollections::of(&Selection::None, &page, &album.title);
    let open_menu = TapeRoot::collection_context_menu_opener(
        page.clone(),
        &album.title,
        album.files,
        false,
        root.clone(),
    );
    let external_root = root.clone();
    let root = root.clone();
    let title = album.title.clone();
    picture_card(id, in_panel)
        .child(artwork(
            album.artwork.as_ref(),
            gpui::ObjectFit::Cover,
            frame,
        ))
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
        .external_drag_payload(move |dragged: &DraggedCollections, _, cx| {
            let scope = crate::root::Collections::of(&dragged.page).export_scope();
            external_root.update(cx, |root, cx| root.stage_external_drag(scope, cx))
        })
        .on_click(move |_, _, cx| {
            root.update(cx, |this, cx| {
                this.open_detail(page.clone(), &title, cx);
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
