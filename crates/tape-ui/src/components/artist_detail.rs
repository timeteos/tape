use gpui::prelude::*;
use gpui::{Context, ObjectFit, div, img, px};
use tape_app::{ArtistAlbumViewModel, LibraryData, TrackRowViewModel};

use crate::root::TapeRoot;
use crate::theme::theme;

impl TapeRoot {
    pub(crate) fn render_artist_detail(&self, cx: &mut Context<Self>) -> gpui::AnyElement {
        let t = theme();
        let artist_detail = match &self.library_view.data {
            LibraryData::ArtistDetail(detail) => detail,
            _ => return div().into_any_element(),
        };

        let Some(artist) = &artist_detail.artist else {
            return div().into_any_element();
        };

        let back_button = div()
            .id("artist-detail-back")
            .cursor_pointer()
            .text_sm()
            .text_color(t.accent)
            .hover(|style| style.text_color(theme().text_primary))
            .child("← Artists")
            .on_click(cx.listener(|this, _, _, cx| {
                if let Err(error) = this.app_shell.back_from_artist() {
                    this.local_error = Some(error.message);
                }
                cx.notify();
            }));

        let artist_header = div()
            .w_full()
            .flex()
            .flex_col()
            .gap_1()
            .child(
                div()
                    .text_2xl()
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .text_color(t.text_primary)
                    .child(artist.artist_name.clone()),
            )
            .child(div().text_sm().text_color(t.text_muted).child(format!(
                "{} albums · {} tracks",
                artist.album_count, artist.track_count
            )));

        div()
            .flex_1()
            .flex()
            .flex_col()
            .overflow_hidden()
            .child(
                div()
                    .id("artist-detail-scroll")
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
                            .child(artist_header)
                            .children(
                                artist_detail.sections.albums.iter().enumerate().map(
                                    |(index, album)| self.render_artist_album(index, album, cx),
                                ),
                            )
                            .when(!artist_detail.sections.loose_tracks.is_empty(), |this| {
                                this.child(self.render_artist_loose_tracks(
                                    &artist_detail.sections.loose_tracks,
                                    cx,
                                ))
                            }),
                    ),
            )
            .into_any_element()
    }

    fn render_artist_album(
        &self,
        index: usize,
        album: &ArtistAlbumViewModel,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        let t = theme();
        let artwork = match &album.album.artwork_path {
            Some(path) => div()
                .w(px(64.))
                .h(px(64.))
                .flex_none()
                .overflow_hidden()
                .rounded_md()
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
                                .child("♪")
                                .into_any_element()
                        }),
                )
                .into_any_element(),
            None => div()
                .w(px(64.))
                .h(px(64.))
                .flex_none()
                .rounded_md()
                .bg(t.artwork_fallback_bg)
                .flex()
                .items_center()
                .justify_center()
                .text_color(t.artwork_fallback_text)
                .child("♪")
                .into_any_element(),
        };

        div()
            .id(("artist-album", index))
            .w_full()
            .flex()
            .flex_col()
            .gap_2()
            .child(
                div().flex().gap_3().items_center().child(artwork).child(
                    div()
                        .flex()
                        .flex_col()
                        .gap_1()
                        .child(
                            div()
                                .font_weight(gpui::FontWeight::SEMIBOLD)
                                .text_color(t.text_primary)
                                .child(album.album.album_title.clone()),
                        )
                        .child(
                            div()
                                .text_sm()
                                .text_color(t.text_muted)
                                .child(format!("{} tracks", album.album.track_count)),
                        ),
                ),
            )
            .child(Self::download_status_button(
                ("artist-album-download", index),
                album.album.download_status,
                {
                    let track_ids = album.album.track_ids.clone();
                    let download_status = album.album.download_status;
                    cx.listener(move |this, _, _, cx| {
                        cx.stop_propagation();
                        if download_status.can_start_download() {
                            if let Err(error) = this
                                .app_shell
                                .download_tracks_from_main_node(track_ids.clone())
                            {
                                this.local_error = Some(error.message);
                            }
                        }
                        cx.notify();
                    })
                },
            ))
            .child(self.render_artist_track_rows(&album.tracks, cx))
            .into_any_element()
    }

    fn render_artist_loose_tracks(
        &self,
        tracks: &[TrackRowViewModel],
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        let t = theme();
        div()
            .id("artist-loose-tracks")
            .w_full()
            .flex()
            .flex_col()
            .gap_2()
            .child(
                div()
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .text_color(t.text_primary)
                    .child("Loose Tracks"),
            )
            .child(self.render_artist_track_rows(tracks, cx))
            .into_any_element()
    }

    fn render_artist_track_rows(
        &self,
        tracks: &[TrackRowViewModel],
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        let t = theme();
        div()
            .w_full()
            .flex()
            .flex_col()
            .children(tracks.iter().enumerate().map(|(index, track)| {
                let track_id = track.id.clone();
                let bg = if track.is_selected {
                    t.track_bg_selected
                } else if track.is_current {
                    t.track_bg_current
                } else {
                    t.track_bg
                };

                let download_track_id = track.id.clone();
                let availability = track.availability;

                div()
                    .id(("artist-detail-track", index))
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
                    .child(div().flex_grow().truncate().child(track.title.clone()))
                    .child(Self::download_status_button(
                        ("artist-detail-track-download", index),
                        availability,
                        cx.listener(move |this, _, _, cx| {
                            cx.stop_propagation();
                            if availability.can_start_download() {
                                if let Err(error) = this
                                    .app_shell
                                    .download_track_from_main_node(download_track_id.clone())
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
            }))
            .into_any_element()
    }
}
