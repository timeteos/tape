use gpui::prelude::*;
use gpui::{Context, ObjectFit, div, img, px};
use tape_app::{
    AppCommand, CatalogCommand, CatalogViewModel, DownloadScope, PlaybackCommand, QueueSource,
};

use crate::components::metadata_editor::EditorOrigin;
use crate::helpers::format_millis;
use crate::root::TapeRoot;
use crate::theme::theme;

impl TapeRoot {
    pub(crate) fn render_album_detail(&self, cx: &mut Context<Self>) -> gpui::AnyElement {
        let t = theme();
        let album = match &self.catalog_view {
            CatalogViewModel::Album(album) => album,
            _ => return div().into_any_element(),
        };

        let back_button = div()
            .id("album-detail-back")
            .cursor_pointer()
            .text_sm()
            .text_color(t.accent)
            .hover(|style| style.text_color(theme().text_primary))
            .child("← Back")
            .on_click(cx.listener(|this, _, _, cx| {
                this.dispatch(AppCommand::Catalog(CatalogCommand::ClosePage));
                cx.notify();
            }));

        let artwork = match &album.artwork_path {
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
                        .with_fallback(artwork_fallback),
                )
                .into_any_element(),
            None => artwork_fallback(),
        };

        let album_header = div().w_full().flex().gap_4().child(artwork).child(
            div()
                .flex()
                .flex_col()
                .justify_center()
                .gap_2()
                .child(
                    div()
                        .text_2xl()
                        .font_weight(gpui::FontWeight::SEMIBOLD)
                        .text_color(t.text_primary)
                        .child(album.name.clone()),
                )
                .child(
                    div()
                        .text_base()
                        .text_color(t.text_secondary)
                        .child(album.artist_name.clone()),
                )
                .child(
                    div()
                        .text_sm()
                        .text_color(t.text_muted)
                        .child(format!("{} tracks", album.tracks.len())),
                )
                .child(self.render_play_buttons("album-play", album.files.local > 0, cx))
                .when(
                    album.files.local > 0 && self.tracklist_view.total_count > 0,
                    |column| {
                        column.child(
                            div().flex().gap_2().children(
                                [(true, "Play next"), (false, "Add to queue")]
                                    .into_iter()
                                    .map(|(next, label)| {
                                        let id = album.id.clone();
                                        Self::ghost_text_button(
                                            ("album-queue", next as usize),
                                            label,
                                            cx.listener(move |this, _, _, cx| {
                                                let source = QueueSource::Album(id.clone());
                                                this.dispatch(AppCommand::Playback(if next {
                                                    PlaybackCommand::PlayNext(source)
                                                } else {
                                                    PlaybackCommand::AddToQueue(source)
                                                }));
                                                cx.notify();
                                            }),
                                        )
                                    }),
                            ),
                        )
                    },
                )
                .child(div().flex().child({
                    let id = album.id.clone();
                    let tracks: Vec<_> = album.tracks.iter().map(|t| t.id.clone()).collect();
                    Self::ghost_text_button(
                        "album-edit",
                        "Edit album",
                        cx.listener(move |this, _, window, cx| {
                            this.open_metadata_editor(
                                tracks.clone(),
                                EditorOrigin::Album(id.clone()),
                                window,
                                cx,
                            );
                            cx.notify();
                        }),
                    )
                }))
                .children(self.render_collection_files(
                    "album-files",
                    DownloadScope::Album(album.id.clone()),
                    format!("\"{}\"", album.name),
                    &album.files,
                    cx,
                )),
        );

        let tracks =
            div()
                .w_full()
                .flex()
                .flex_col()
                .children(album.tracks.iter().enumerate().map(|(index, track)| {
                    let track_id = track.id.clone();
                    let tag_menu_track_id = track.id.clone();
                    let tag_menu_track_title = track.title.clone();
                    // Only a track whose file is on this device can be played.
                    let playable = matches!(track.file, tape_app::FileStatus::Local(_));
                    let tag_button_active = self
                        .track_tag_menu
                        .as_ref()
                        .is_some_and(|menu| menu.track_id == track.id);
                    let duration = track
                        .duration_ms
                        .map(format_millis)
                        .unwrap_or_else(|| "--:--".to_owned());

                    div()
                        .id(("album-detail-track", index))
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
                            ("album-detail-file-status", index),
                            track,
                            cx,
                        ))
                        .child(track_artwork(track.artwork_path.clone()))
                        .child(
                            div()
                                .flex_grow(1.)
                                .truncate()
                                .text_left()
                                .child(track.title.clone()),
                        )
                        .child(Self::track_tag_button(
                            ("album-detail-track-tags", index),
                            tag_button_active,
                            cx.listener(move |this, event: &gpui::ClickEvent, _, cx| {
                                cx.stop_propagation();
                                this.open_track_tag_menu(
                                    tag_menu_track_id.clone(),
                                    tag_menu_track_title.clone(),
                                    event.position(),
                                );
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
                        .on_mouse_down(
                            gpui::MouseButton::Right,
                            Self::track_context_menu_opener(track, cx),
                        )
                        .on_click(cx.listener(move |this, _, _, cx| {
                            if playable {
                                this.activate_track_from_view(track_id.clone());
                            }
                            cx.notify();
                        }))
                }));

        div()
            .flex_1()
            .flex()
            .flex_col()
            .p_3()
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
                            .child(tracks),
                    ),
            )
            .into_any_element()
    }
}

fn artwork_fallback() -> gpui::AnyElement {
    let t = theme();
    div()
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
