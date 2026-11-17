use gpui::prelude::*;
use gpui::{Context, ObjectFit, div, img, px};
use tape_app::{
    AlbumViewModel, AppCommand, CatalogCommand, CatalogViewModel, DownloadScope, TrackRowViewModel,
};

use crate::helpers::{format_millis, with_year};
use crate::root::{TagTarget, TapeRoot};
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
            .child("← Back")
            .on_click(cx.listener(|this, _, _, cx| {
                this.dispatch(AppCommand::Catalog(CatalogCommand::ClosePage));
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
            )))
            .child(div().py_1().child(self.render_play_buttons(
                "artist-play",
                artist.files.local > 0,
                cx,
            )))
            .children(self.render_collection_files(
                "artist-files",
                DownloadScope::Artist(artist.id.clone()),
                format!("\"{}\"", artist.name),
                &artist.files,
                cx,
            ));

        div()
            .flex_1()
            .flex()
            .flex_col()
            .p_3()
            .overflow_hidden()
            .child(
                div()
                    .id("artist-detail-scroll")
                    .size_full()
                    .overflow_y_scroll()
                    .track_scroll(&self.scroll.page)
                    .child(
                        div()
                            .w_full()
                            .p_3()
                            .flex()
                            .flex_col()
                            .gap_4()
                            .child(back_button)
                            .child(header)
                            .children(artist.albums.iter().enumerate().map(|(index, album)| {
                                let first_row = artist.albums[..index]
                                    .iter()
                                    .map(|before| before.tracks.len())
                                    .sum();
                                self.render_artist_album(index, first_row, album, cx)
                            })),
                    ),
            )
            .into_any_element()
    }

    /// `first_row`: the place in the page of the album's first track row.
    fn render_artist_album(
        &self,
        index: usize,
        first_row: usize,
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
                        .child(div().text_sm().text_color(t.text_muted).child(with_year(
                            format!("{} tracks", album.tracks.len()),
                            album.year,
                        ))),
                ),
            )
            .child(self.render_artist_track_rows(first_row, &album.tracks, cx))
            .into_any_element()
    }

    /// The rows of an album's tracks, the first being row `first_row` of the
    /// page: the selection counts the rows of all its albums.
    fn render_artist_track_rows(
        &self,
        first_row: usize,
        tracks: &[TrackRowViewModel],
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        let t = theme();
        div()
            .w_full()
            .flex()
            .flex_col()
            .children(tracks.iter().enumerate().map(|(index, track)| {
                let row_index = first_row + index;
                let tag_menu_track_id = track.id.clone();
                let tag_menu_track_title = track.title.clone();
                // Only a track whose file is on this device can be played.
                let playable = matches!(track.file, tape_app::FileStatus::Local(_));
                let tag_button_active = self.tag_picker_on(&track.id);
                let duration = track
                    .duration_ms
                    .map(format_millis)
                    .unwrap_or_else(|| "--:--".to_owned());

                let row = div()
                    .id(("artist-detail-track", row_index))
                    .w_full()
                    .min_h(px(36.))
                    .px_3()
                    .py_1()
                    .bg(t.track_bg)
                    .when(!playable, |row| row.text_color(t.text_muted))
                    .hover(|style| style.bg(theme().track_bg_hover))
                    .border_b_1()
                    .border_color(t.border)
                    .cursor_pointer()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(self.file_status_icon(
                        ("artist-detail-file-status", row_index),
                        track,
                        cx,
                    ))
                    .child(track_artwork(track.artwork_path.clone()))
                    .child(div().flex_grow(1.).truncate().child(track.title.clone()))
                    .child(Self::track_tag_button(
                        ("artist-detail-track-tags", row_index),
                        tag_button_active,
                        cx.listener(move |this, event: &gpui::ClickEvent, window, cx| {
                            cx.stop_propagation();
                            this.open_tag_picker(
                                TagTarget::Track(tag_menu_track_id.clone()),
                                tag_menu_track_title.clone(),
                                event.position(),
                                window,
                                cx,
                            );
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
                    );
                self.track_row_behaviour(row, row_index, track, cx)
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
