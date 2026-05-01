use gpui::prelude::*;
use gpui::{Context, ObjectFit, div, img, px};
use tape_app::{AlbumData, AlbumSortAttribute, LibraryData};

use crate::components::uniform_grid::uniform_grid;
use crate::root::TapeRoot;
use crate::theme::theme;

/// Minimum album card size in pixels. Cards will never be smaller than this.
const MIN_CARD_SIZE: f32 = 250.0;
/// Gap between cards in pixels.
const CARD_GAP: f32 = 12.0;
/// Vertical padding for the grid.
const GRID_PADDING_Y: f32 = 12.0;

impl TapeRoot {
    fn album_data(&self) -> Option<&AlbumData> {
        match &self.library_view.data {
            LibraryData::Album(data) => Some(data),
            _ => None,
        }
    }

    pub(crate) fn render_album_sort_header(&self, cx: &mut Context<Self>) -> gpui::AnyElement {
        let t = theme();
        let (sort_attribute, sort_ascending) = match self.album_data() {
            Some(data) => (data.sort_attribute, data.sort_ascending),
            None => (AlbumSortAttribute::Artist, true),
        };

        div()
            .w_full()
            .h(px(28.))
            .flex()
            .items_center()
            .gap_3()
            .text_sm()
            .text_color(t.text_secondary)
            .children(
                [AlbumSortAttribute::Name, AlbumSortAttribute::Artist]
                    .into_iter()
                    .enumerate()
                    .map(|(index, attribute)| {
                        let suffix = if sort_attribute == attribute {
                            if sort_ascending { " ↑" } else { " ↓" }
                        } else {
                            ""
                        };

                        div()
                            .id(("album-sort", index))
                            .cursor_pointer()
                            .child(format!("{}{}", attribute.label(), suffix))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                if let Err(error) = this.app_shell.toggle_album_sort(attribute) {
                                    this.local_error = Some(error.message);
                                }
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
                .flex()
                .items_center()
                .justify_center()
                .text_color(t.text_muted)
                .child("No albums found.")
                .into_any_element();
        }

        let album_count = album_data.total_count;
        let albums = album_data.rows.clone();
        let entity = cx.entity().clone();

        div()
            .flex_1()
            .flex()
            .flex_col()
            .gap_2()
            .overflow_hidden()
            .child(
                div()
                    .text_sm()
                    .text_color(t.text_muted)
                    .child(format!("{} albums", album_count)),
            )
            .child(self.render_album_sort_header(cx))
            .child(
                uniform_grid(
                    "album-grid",
                    albums.len(),
                    None,
                    move |index, _window, _cx| {
                        let album = &albums[index];
                        let t = theme();
                        let album_id = album.album_id.clone();
                        let album_title = album.album_title.clone();
                        let download_album_title = album_title.clone();
                        let artist_name = album.artist_name.clone();
                        let artwork_path = album.artwork_path.clone();
                        let track_count = album.track_count;
                        let track_ids = album.track_ids.clone();
                        let download_status = album.download_status;
                        let entity = entity.clone();
                        let download_entity = entity.clone();

                        let artwork_element = match &artwork_path {
                            Some(path) => div()
                                .w_full()
                                .flex_1()
                                .overflow_hidden()
                                .child(
                                    img(path.clone())
                                        .size_full()
                                        .object_fit(ObjectFit::Cover)
                                        .with_fallback(|| {
                                            let t = theme();
                                            div()
                                                .size_full()
                                                .bg(t.artwork_fallback_bg)
                                                .flex()
                                                .items_center()
                                                .justify_center()
                                                .text_color(t.artwork_fallback_text)
                                                .text_xl()
                                                .child("♪")
                                                .into_any_element()
                                        }),
                                )
                                .into_any_element(),
                            None => div()
                                .w_full()
                                .flex_1()
                                .bg(t.artwork_fallback_bg)
                                .flex()
                                .items_center()
                                .justify_center()
                                .text_color(t.artwork_fallback_text)
                                .text_xl()
                                .child("♪")
                                .into_any_element(),
                        };

                        let track_label = if track_count == 1 {
                            "1 track".to_string()
                        } else {
                            format!("{} tracks", track_count)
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
                            .child(artwork_element)
                            .child(
                                div()
                                    .p_2()
                                    .flex()
                                    .flex_col()
                                    .gap_1()
                                    .child(
                                        div()
                                            .text_color(t.text_primary)
                                            .font_weight(gpui::FontWeight::SEMIBOLD)
                                            .truncate()
                                            .child(album_title),
                                    )
                                    .child(
                                        div()
                                            .text_sm()
                                            .text_color(t.text_secondary)
                                            .truncate()
                                            .child(artist_name),
                                    )
                                    .child(
                                        div().text_xs().text_color(t.text_muted).child(track_label),
                                    )
                                    .child(Self::download_status_button(
                                        ("album-download", index),
                                        download_status,
                                        move |_, _, cx| {
                                            cx.stop_propagation();
                                            if download_status.can_start_download() {
                                                let track_ids = track_ids.clone();
                                                let title =
                                                    format!("album \"{}\"", download_album_title);
                                                download_entity.update(cx, |this, cx| {
                                                    this.prompt_or_download_tracks(
                                                        track_ids, title,
                                                    );
                                                    cx.notify();
                                                });
                                            }
                                        },
                                    )),
                            )
                            .on_click(move |_, _, cx| {
                                entity.update(cx, |this, cx| {
                                    match album_id.clone() {
                                        Some(album_id) => {
                                            if let Err(error) = this.app_shell.view_album(album_id)
                                            {
                                                this.local_error = Some(error.message);
                                            }
                                        }
                                        None => {
                                            this.local_error = Some(
                                                "This album does not have a stable id.".to_owned(),
                                            );
                                        }
                                    }
                                    cx.notify();
                                });
                            })
                            .into_any_element()
                    },
                )
                .min_item_width(px(MIN_CARD_SIZE))
                .item_extra_height(px(100.0))
                .gap(px(CARD_GAP))
                .py(px(GRID_PADDING_Y)),
            )
            .into_any_element()
    }
}
