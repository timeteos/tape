use gpui::prelude::*;
use gpui::{Context, ObjectFit, div, img, px};
use tape_app::LibraryData;

use crate::root::TapeRoot;
use crate::theme::theme;

impl TapeRoot {
    pub(crate) fn render_album_detail(&self, cx: &mut Context<Self>) -> gpui::AnyElement {
        let t = theme();

        let album_detail = match &self.library_view.data {
            LibraryData::AlbumDetail(detail) => detail,
            _ => return div().into_any_element(),
        };

        let Some(album) = &album_detail.album else {
            return div().into_any_element();
        };

        // -- Back button --
        let back_button = div()
            .id("album-detail-back")
            .cursor_pointer()
            .text_sm()
            .text_color(t.accent)
            .hover(|style| style.text_color(theme().text_primary))
            .child("← Albums")
            .on_click(cx.listener(|this, _, _, cx| {
                if let Err(error) = this.app_shell.back_from_album() {
                    this.local_error = Some(error.message);
                }
                cx.notify();
            }));

        // -- Album artwork (200×200) --
        let artwork_element = match &album.artwork_path {
            Some(path) => div()
                .w(px(200.))
                .h(px(200.))
                .flex_none()
                .overflow_hidden()
                .rounded_lg()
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
                .w(px(200.))
                .h(px(200.))
                .flex_none()
                .rounded_lg()
                .bg(t.artwork_fallback_bg)
                .flex()
                .items_center()
                .justify_center()
                .text_color(t.artwork_fallback_text)
                .text_xl()
                .child("♪")
                .into_any_element(),
        };

        // -- Album metadata --
        let track_label = if album.track_count == 1 {
            "1 track".to_string()
        } else {
            format!("{} tracks", album.track_count)
        };

        let album_track_ids = album.track_ids.clone();
        let album_download_status = album.download_status;
        let album_info = div()
            .flex()
            .flex_col()
            .justify_center()
            .gap_2()
            .child(
                div()
                    .text_2xl()
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .text_color(t.text_primary)
                    .child(album.album_title.clone()),
            )
            .child(
                div()
                    .text_base()
                    .text_color(t.text_secondary)
                    .child(album.artist_name.clone()),
            )
            .child(div().text_sm().text_color(t.text_muted).child(track_label))
            .child(Self::download_status_button(
                ("album-detail-download", album_detail.album_index),
                album_download_status,
                cx.listener(move |this, _, _, cx| {
                    cx.stop_propagation();
                    if album_download_status.can_start_download() {
                        if let Err(error) = this
                            .app_shell
                            .download_tracks_from_main_node(album_track_ids.clone())
                        {
                            this.local_error = Some(error.message);
                        }
                    }
                    cx.notify();
                }),
            ));

        // -- Album header row --
        let album_header = div()
            .w_full()
            .flex()
            .gap_4()
            .child(artwork_element)
            .child(album_info);

        // -- Track list --
        let track_rows =
            div()
                .w_full()
                .flex()
                .flex_col()
                .children(
                    album_detail
                        .tracks
                        .iter()
                        .enumerate()
                        .map(|(index, track)| {
                            let is_current = track.is_current;
                            let is_selected = track.is_selected;

                            let bg = if is_selected {
                                t.track_bg_selected
                            } else if is_current {
                                t.track_bg_current
                            } else {
                                t.track_bg
                            };

                            let track_id = track.id.clone();
                            let download_track_id = track.id.clone();
                            let availability = track.availability;

                            div()
                                .id(("album-detail-track", index))
                                .w_full()
                                .min_h(px(32.))
                                .px_3()
                                .py_1()
                                .bg(bg)
                                .hover(|style| style.bg(theme().track_bg_hover))
                                .border_b_1()
                                .border_color(t.border)
                                .cursor_pointer()
                                .flex()
                                .items_center()
                                .gap_2()
                                .child(
                                    div()
                                        .flex_grow()
                                        .truncate()
                                        .text_left()
                                        .font_weight(if is_current {
                                            gpui::FontWeight::SEMIBOLD
                                        } else {
                                            gpui::FontWeight::NORMAL
                                        })
                                        .child(track.title.clone()),
                                )
                                .child(Self::download_status_button(
                                    ("album-detail-track-download", index),
                                    availability,
                                    cx.listener(move |this, _, _, cx| {
                                        cx.stop_propagation();
                                        if availability.can_start_download() {
                                            if let Err(error) =
                                                this.app_shell.download_track_from_main_node(
                                                    download_track_id.clone(),
                                                )
                                            {
                                                this.local_error = Some(error.message);
                                            }
                                        }
                                        cx.notify();
                                    }),
                                ))
                                .child(
                                    div()
                                        .w(t.duration_column_width)
                                        .flex_none()
                                        .truncate()
                                        .text_left()
                                        .text_color(t.text_muted)
                                        .child(track.duration_label.clone()),
                                )
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.activate_track_from_view(track_id.clone());
                                    cx.notify();
                                }))
                        }),
                );

        // -- Assemble the full scrollable view --
        div()
            .flex_1()
            .flex()
            .flex_col()
            .overflow_hidden()
            .child(
                div()
                    .id("album-detail-scroll")
                    .size_full()
                    .overflow_y_scroll()
                    .child(
                        div()
                            .w_full()
                            .p_3()
                            .flex()
                            .flex_col()
                            .gap_4()
                            .child(back_button)
                            .child(album_header)
                            .child(track_rows),
                    ),
            )
            .into_any_element()
    }
}
