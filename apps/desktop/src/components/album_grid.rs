use gpui::prelude::*;
use gpui::{Context, ObjectFit, div, img, px, relative};
use tape_app::{
    AlbumSortAttribute, AlbumsViewModel, AppCommand, CatalogCommand, CatalogViewModel,
    DEFAULT_ALBUM_SORT, SortOrder,
};

use crate::components::downloads::collection_badge;
use crate::components::uniform_grid::uniform_grid;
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
            .unwrap_or(DEFAULT_ALBUM_SORT);
        let current = sort[0];

        div()
            .w_full()
            .h(px(28.))
            .flex()
            .items_center()
            .gap_3()
            .text_sm()
            .text_color(t.text_secondary)
            .children(
                [AlbumSortKey::Title, AlbumSortKey::Artist]
                    .into_iter()
                    .enumerate()
                    .map(|(index, key)| {
                        let next = next_album_sort(key, current);
                        let suffix = if same_album_sort_key(current, next) {
                            sort_suffix(current)
                        } else {
                            ""
                        };

                        div()
                            .id(("album-sort", index))
                            .cursor_pointer()
                            .child(format!("{}{}", album_sort_label(next), suffix))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.dispatch(AppCommand::Catalog(CatalogCommand::SetAlbumSort(
                                    next,
                                )));
                                cx.notify();
                            }))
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

        // No bottom padding: the grid scrolls down to the window's edge, and
        // its own padding spaces the last row.
        div()
            .flex_1()
            .flex_basis(relative(0.))
            .min_h_0()
            .flex()
            .flex_col()
            .gap_2()
            .px_3()
            .pt_3()
            .overflow_hidden()
            .child(self.render_album_sort_header(cx))
            .child(
                // The grid fills its parent's height: give it the space left
                // under the sort header, not the whole column.
                div().flex_1().flex_basis(relative(0.)).min_h_0().child(
                    uniform_grid(
                        "album-grid",
                        albums.len(),
                        None,
                        move |index, _window, _cx| {
                            let album = &albums[index];
                            let t = theme();
                            let album_id = album.id.clone();
                            let title = album.title.clone();
                            let artist = album.artist.clone();
                            let artwork_path = album.artwork_path.clone();
                            let entity = entity.clone();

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
                                .on_click(move |_, _, cx| {
                                    entity.update(cx, |this, cx| {
                                        this.dispatch(AppCommand::Catalog(
                                            CatalogCommand::OpenAlbum(album_id.clone()),
                                        ));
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
                    .py(px(GRID_PADDING_Y)),
                ),
            )
            .into_any_element()
    }
}

#[derive(Clone, Copy)]
enum AlbumSortKey {
    Title,
    Artist,
}

fn album_sort_label(attribute: AlbumSortAttribute) -> &'static str {
    match attribute {
        AlbumSortAttribute::Title(_) => "Title",
        AlbumSortAttribute::Artist(_) => "Artist",
        AlbumSortAttribute::Year(_) => "Year",
    }
}

fn same_album_sort_key(left: AlbumSortAttribute, right: AlbumSortAttribute) -> bool {
    matches!(
        (left, right),
        (AlbumSortAttribute::Title(_), AlbumSortAttribute::Title(_))
            | (AlbumSortAttribute::Artist(_), AlbumSortAttribute::Artist(_))
            | (AlbumSortAttribute::Year(_), AlbumSortAttribute::Year(_))
    )
}

fn next_album_sort(key: AlbumSortKey, current: AlbumSortAttribute) -> AlbumSortAttribute {
    let order = if matches!(
        (key, current),
        (AlbumSortKey::Title, AlbumSortAttribute::Title(_))
            | (AlbumSortKey::Artist, AlbumSortAttribute::Artist(_))
    ) {
        toggle_order(album_sort_order(current))
    } else {
        // A newly chosen key starts A to Z.
        SortOrder::Up
    };

    match key {
        AlbumSortKey::Title => AlbumSortAttribute::Title(order),
        AlbumSortKey::Artist => AlbumSortAttribute::Artist(order),
    }
}

fn album_sort_order(attribute: AlbumSortAttribute) -> SortOrder {
    match attribute {
        AlbumSortAttribute::Title(order)
        | AlbumSortAttribute::Artist(order)
        | AlbumSortAttribute::Year(order) => order,
    }
}

fn toggle_order(order: SortOrder) -> SortOrder {
    match order {
        SortOrder::Up => SortOrder::Down,
        SortOrder::Down => SortOrder::Up,
    }
}

fn sort_suffix(attribute: AlbumSortAttribute) -> &'static str {
    match album_sort_order(attribute) {
        SortOrder::Up => " ↑",
        SortOrder::Down => " ↓",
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
