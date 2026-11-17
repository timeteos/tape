use gpui::prelude::*;
use gpui::{Context, ObjectFit, div, img, px, relative};
use tape_app::{
    AlbumSortKey, AlbumsViewModel, AppCommand, CatalogCommand, CatalogViewModel, SortBy,
    default_album_sort,
};

use crate::components::downloads::collection_badge;
use crate::components::drag::{DragPreview, DraggedAlbum};
use crate::components::rail::Rail;
use crate::components::sort_header::{sort_header_cell, sort_mark};
use crate::components::uniform_grid::uniform_grid;
use crate::helpers::with_year;
use crate::root::TapeRoot;
use crate::theme::theme;

/// Card widths, in logical pixels (GPUI `px` already includes the display
/// scale factor, so these are points, not device pixels). Cards grow from
/// the min to fill a row, stop at the max, and the grid is then centered.
const MIN_CARD_SIZE: f32 = 180.0;
const MAX_CARD_SIZE: f32 = 220.0;
const CARD_GAP: f32 = 12.0;
const GRID_PADDING_Y: f32 = 12.0;

impl TapeRoot {
    fn album_data(&self) -> Option<&AlbumsViewModel> {
        match &self.catalog_view {
            CatalogViewModel::Albums(data) => Some(data),
            _ => None,
        }
    }

    pub(crate) fn render_album_sort_header(&self, cx: &mut Context<Self>) -> gpui::AnyElement {
        let t = theme();
        let sort = self
            .album_data()
            .map(|data| data.sort)
            .unwrap_or_else(default_album_sort);

        div()
            .w_full()
            .h(px(28.))
            .flex()
            .items_center()
            .gap_3()
            .pr_4()
            .text_sm()
            .text_color(t.text_secondary)
            .children(
                [
                    AlbumSortKey::Title,
                    AlbumSortKey::Artist,
                    AlbumSortKey::Year,
                ]
                .into_iter()
                .enumerate()
                .map(|(index, key)| {
                    let next = SortBy::clicked(&sort, key);
                    sort_header_cell(
                        ("album-sort", index),
                        album_sort_label(key),
                        sort_mark(&sort, key),
                        cx.listener(move |this, _, _, cx| {
                            this.dispatch(AppCommand::Catalog(CatalogCommand::SetAlbumSort(next)));
                            cx.notify();
                        }),
                    )
                }),
            )
            .into_any_element()
    }

    pub(crate) fn render_album_grid(&self, cx: &mut Context<Self>) -> gpui::AnyElement {
        let t = theme();
        let Some(album_data) = self.album_data() else {
            return div().into_any_element();
        };

        if album_data.rows.is_empty() {
            return div()
                .flex_1()
                .p_3()
                .flex()
                .items_center()
                .justify_center()
                .text_color(t.text_muted)
                .child("No albums found.")
                .into_any_element();
        }

        let albums = album_data.rows.clone();
        let entity = cx.entity().clone();
        let notify_id = entity.entity_id();
        let handle = self.scroll.albums.0.borrow().base_handle.clone();
        let grid = uniform_grid(
            "album-grid",
            albums.len(),
            self.scroll.albums.clone(),
            move |index, _window, _cx| {
                let album = &albums[index];
                let t = theme();
                let album_id = album.id.clone();
                let title = album.title.clone();
                let artist = with_year(album.artist.clone(), album.year);
                let artwork_path = album.artwork_path.clone();
                let entity = entity.clone();
                let dragged = DraggedAlbum {
                    id: album.id.clone(),
                    label: album.title.clone().into(),
                };
                let open_menu = TapeRoot::album_context_menu_opener(album, entity.clone());

                let artwork = match artwork_path {
                    Some(path) => div()
                        .w_full()
                        .flex_1()
                        .overflow_hidden()
                        .child(
                            img(path)
                                .size_full()
                                .object_fit(ObjectFit::Cover)
                                .with_fallback(artwork_fallback),
                        )
                        .into_any_element(),
                    None => artwork_fallback(),
                };

                div()
                    .id(("album-card", index))
                    .size_full()
                    .bg(t.bg_surface)
                    .rounded_lg()
                    .overflow_hidden()
                    .cursor_pointer()
                    .hover(|style| style.bg(theme().bg_muted))
                    .flex()
                    .flex_col()
                    .child(artwork)
                    .child(
                        div()
                            .p_2()
                            .flex()
                            .flex_col()
                            .gap_1()
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap_1()
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w_0()
                                            .text_color(t.text_primary)
                                            .font_weight(gpui::FontWeight::SEMIBOLD)
                                            .truncate()
                                            .child(title),
                                    )
                                    .children(collection_badge(&album.files)),
                            )
                            .child(
                                div()
                                    .text_sm()
                                    .text_color(t.text_secondary)
                                    .truncate()
                                    .child(artist),
                            ),
                    )
                    .on_mouse_down(gpui::MouseButton::Right, open_menu)
                    .on_drag(dragged, |dragged, _, _, cx| {
                        DragPreview::new(&dragged.label, cx)
                    })
                    .on_click(move |_, _, cx| {
                        entity.update(cx, |this, cx| {
                            this.dispatch(AppCommand::Catalog(CatalogCommand::OpenAlbum(
                                album_id.clone(),
                            )));
                            cx.notify();
                        });
                    })
                    .into_any_element()
            },
        )
        .min_item_width(px(MIN_CARD_SIZE))
        .max_item_width(px(MAX_CARD_SIZE))
        .item_extra_height(px(72.0))
        .gap(px(CARD_GAP))
        .py(px(GRID_PADDING_Y));
        // As the grid was laid out last.
        let per_line = grid.columns(handle.bounds().size.width);
        let rail = Rail {
            handle: &handle,
            state: &self.rails.albums,
            notify_id,
            rows: album_data.rows.len(),
            per_line,
            marks: &album_data.marks,
            label_at: &|index| {
                let album = album_data.rows.get(index)?;
                Some(match album_data.sort.first()?.key {
                    AlbumSortKey::Title => album.title.clone(),
                    AlbumSortKey::Artist => album.artist.clone(),
                    AlbumSortKey::Year => {
                        album.year.map_or("—".to_owned(), |year| year.to_string())
                    }
                })
            },
        }
        .render();

        // No bottom padding: the grid scrolls down to the window's edge, and
        // its own padding spaces the last row. No right padding either: the
        // rail is at the window's edge, and the grid leaves room for it.
        div()
            .flex_1()
            .flex_basis(relative(0.))
            .min_h_0()
            .flex()
            .flex_col()
            .gap_2()
            .pl_3()
            .pt_3()
            .overflow_hidden()
            .child(self.render_album_sort_header(cx))
            .child(
                // The grid fills its parent's height: give it the space left
                // under the sort header, not the whole column.
                div()
                    .flex_1()
                    .flex_basis(relative(0.))
                    .min_h_0()
                    .relative()
                    .pr_4()
                    .child(grid)
                    .child(rail),
            )
            .into_any_element()
    }
}

fn album_sort_label(key: AlbumSortKey) -> &'static str {
    match key {
        AlbumSortKey::Title => "Title",
        AlbumSortKey::Artist => "Artist",
        AlbumSortKey::Year => "Year",
    }
}

fn artwork_fallback() -> gpui::AnyElement {
    let t = theme();
    div()
        .w_full()
        .flex_1()
        .bg(t.artwork_fallback_bg)
        .flex()
        .items_center()
        .justify_center()
        .text_color(t.artwork_fallback_text)
        .text_xl()
        .child("♪")
        .into_any_element()
}
