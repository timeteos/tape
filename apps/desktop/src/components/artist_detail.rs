use gpui::prelude::*;
use gpui::{Context, ObjectFit, div, img, px};
use tape_app::{AlbumViewModel, CatalogGroupSort, CatalogViewModel, TrackRowViewModel};

use crate::helpers::format_millis;
use crate::root::TapeRoot;
use crate::theme::theme;

impl TapeRoot {
    pub(crate) fn render_artist_detail(&self, cx: &mut Context<Self>) -> gpui::AnyElement {
        let t = theme();
        let artist = match &self.catalog_view {
            CatalogViewModel::Artist(artist) => artist,
            _ => return div().into_any_element(),
        };

        let track_count: usize = artist.albums.iter().map(|album| album.tracks.len()).sum();
        let back_button = div()
            .id("artist-detail-back")
            .cursor_pointer()
            .text_sm()
            .text_color(t.accent)
            .hover(|style| style.text_color(theme().text_primary))
            .child("← Artists")
            .on_click(cx.listener(|this, _, _, cx| {
                this.set_catalog_query(CatalogGroupSort::Artist, 0..200);
                cx.notify();
            }));

        let header = div()
            .w_full()
            .flex()
            .flex_col()
            .gap_1()
            .child(
                div()
                    .text_2xl()
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .text_color(t.text_primary)
                    .child(artist.name.clone()),
            )
            .child(div().text_sm().text_color(t.text_muted).child(format!(
                "{} albums · {track_count} tracks",
                artist.albums.len()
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
                            .child(header)
                            .children(
                                artist.albums.iter().enumerate().map(|(index, album)| {
                                    self.render_artist_album(index, album, cx)
                                }),
                            ),
                    ),
            )
            .into_any_element()
    }

    fn render_artist_album(
        &self,
        index: usize,
        album: &AlbumViewModel,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        let t = theme();
        let artwork = match &album.artwork_path {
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
                        .with_fallback(artwork_fallback),
                )
                .into_any_element(),
            None => artwork_fallback(),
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
                                .child(album.name.clone()),
                        )
                        .child(
                            div()
                                .text_sm()
                                .text_color(t.text_muted)
                                .child(format!("{} tracks", album.tracks.len())),
                        ),
                ),
            )
            .child(self.render_artist_track_rows(&album.tracks, cx))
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
                let download_track_id = track.id.clone();
                let download_track_title = track.title.clone();
                let tag_menu_track_id = track.id.clone();
                let tag_menu_track_title = track.title.clone();
                let tag_menu_tag_ids = track.tag_ids.clone();
                let availability = track.availability.clone();
                let can_download = matches!(availability, tape_app::TrackAvailability::Remote);
                let tag_button_active = !track.tag_ids.is_empty()
                    || self
                        .track_tag_menu
                        .as_ref()
                        .is_some_and(|menu| menu.track_id == track.id);
                let duration = track
                    .duration_ms
                    .map(format_millis)
                    .unwrap_or_else(|| "--:--".to_owned());

                div()
                    .id(("artist-detail-track", index))
                    .w_full()
                    .min_h(px(36.))
                    .px_3()
                    .py_1()
                    .bg(t.track_bg)
                    .hover(|style| style.bg(theme().track_bg_hover))
                    .border_b_1()
                    .border_color(t.border)
                    .cursor_pointer()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(track_artwork(track.artwork_path.clone()))
                    .child(div().flex_grow(1.).truncate().child(track.title.clone()))
                    .child(Self::track_tag_button(
                        ("artist-detail-track-tags", index),
                        tag_button_active,
                        cx.listener(move |this, event: &gpui::ClickEvent, _, cx| {
                            cx.stop_propagation();
                            this.open_track_tag_menu(
                                tag_menu_track_id.clone(),
                                tag_menu_track_title.clone(),
                                tag_menu_tag_ids.clone(),
                                event.position(),
                            );
                            cx.notify();
                        }),
                    ))
                    .child(Self::download_status_button(
                        ("artist-detail-track-download", index),
                        availability,
                        cx.listener(move |this, _, _, cx| {
                            cx.stop_propagation();
                            if can_download {
                                this.prompt_or_download_track(
                                    download_track_id.clone(),
                                    download_track_title.clone(),
                                );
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
                            .child(duration),
                    )
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.activate_track_from_view(track_id.clone());
                        cx.notify();
                    }))
            }))
            .into_any_element()
    }
}

fn artwork_fallback() -> gpui::AnyElement {
    let t = theme();
    div()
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
        .into_any_element()
}

fn track_artwork(path: Option<std::path::PathBuf>) -> gpui::AnyElement {
    let t = theme();
    let fallback = move || {
        div()
            .w(px(28.))
            .h(px(28.))
            .flex_none()
            .rounded_sm()
            .bg(t.artwork_fallback_bg)
            .flex()
            .items_center()
            .justify_center()
            .text_color(t.artwork_fallback_text)
            .text_xs()
            .child("♪")
            .into_any_element()
    };

    match path {
        Some(path) => div()
            .w(px(28.))
            .h(px(28.))
            .flex_none()
            .rounded_sm()
            .overflow_hidden()
            .child(
                img(path)
                    .size_full()
                    .object_fit(ObjectFit::Cover)
                    .with_fallback(fallback),
            )
            .into_any_element(),
        None => fallback(),
    }
}
