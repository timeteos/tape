//! Album detail with selectable header metadata.

use gpui::prelude::*;
use gpui::{Context, div, px};
use tape_app::{AppCommand, CatalogViewModel, DownloadScope, PlaybackCommand, QueueSource};

use crate::components::metadata_editor::EditorOrigin;
use crate::components::rail::catalog_gutters;
use crate::components::selectable_text::selectable_text;
use crate::components::tooltip::Tooltip;
use crate::components::track_list::artwork;
use crate::components::ui::{link_button, v_flex};
use crate::helpers::with_year;
use crate::root::TapeRoot;
use crate::theme::theme;

/// The album's cover, in pixels: the size of its thumbnail.
const ALBUM_ARTWORK_SIZE: f32 = 256.;

impl TapeRoot {
    pub(crate) fn render_album_detail(&self, cx: &mut Context<Self>) -> gpui::AnyElement {
        let t = theme();
        let album = match &self.catalog_view {
            CatalogViewModel::Album(album) => album,
            _ => return div().into_any_element(),
        };

        let back_button = Self::detail_back_button("album-detail-back", cx);

        let artwork = artwork(album.artwork_path.clone(), gpui::ObjectFit::Cover, || {
            div()
                .w(px(ALBUM_ARTWORK_SIZE))
                .h(px(ALBUM_ARTWORK_SIZE))
                .flex_none()
                .rounded_lg()
                .text_xl()
        });
        let artwork = div()
            .id("album-cover")
            .flex_none()
            .when_some(album.cover, |cover, blob| {
                let thumbnail = album.artwork_path.clone();
                cover
                    .cursor_pointer()
                    .tooltip(Tooltip::builder("View cover".into(), Vec::new()))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.open_cover_viewer(blob, thumbnail.clone(), window, cx);
                    }))
            })
            .child(artwork);

        let album_header = div().w_full().flex().gap_4().child(artwork).child(
            v_flex()
                .justify_center()
                .gap_2()
                .child(
                    div()
                        .text_2xl()
                        .font_weight(gpui::FontWeight::SEMIBOLD)
                        .text_color(t.text_primary)
                        .child(selectable_text("album-title", album.name.clone())),
                )
                .child(
                    div()
                        .text_base()
                        .text_color(t.text_secondary)
                        .child(selectable_text(
                            "album-artist-year",
                            with_year(album.artist_name.clone(), album.year),
                        )),
                )
                .child(
                    div()
                        .text_sm()
                        .text_color(t.text_muted)
                        .child(selectable_text(
                            "album-track-count",
                            format!("{} tracks", album.tracks.len()),
                        )),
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
                                        link_button(
                                            ("album-queue", next as usize),
                                            label,
                                            Some(Box::new(cx.listener(move |this, _, _, cx| {
                                                let source = QueueSource::Album(id.clone());
                                                this.dispatch(AppCommand::Playback(if next {
                                                    PlaybackCommand::PlayNext(source)
                                                } else {
                                                    PlaybackCommand::AddToQueue(source)
                                                }));
                                                cx.notify();
                                            }))),
                                        )
                                    }),
                            ),
                        )
                    },
                )
                .child(div().flex().child({
                    let id = album.id.clone();
                    let tracks: Vec<_> = album.tracks.iter().map(|t| t.id.clone()).collect();
                    link_button(
                        "album-edit",
                        "Edit album",
                        Some(Box::new(cx.listener(move |this, _, window, cx| {
                            this.open_metadata_editor(
                                tracks.clone(),
                                EditorOrigin::Album(id.clone()),
                                window,
                                cx,
                            );
                            cx.notify();
                        }))),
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

        let tracks = v_flex().w_full().children(
            album
                .tracks
                .iter()
                .enumerate()
                .flat_map(|(index, track)| {
                    let disc_header = album
                        .discs
                        .iter()
                        .position(|disc| disc.tracks.start == index)
                        .map(|position| disc_header(&album.discs[position], position));
                    let leading = div()
                        .w(px(28.))
                        .flex_none()
                        .text_right()
                        .text_color(t.text_muted)
                        .children(track.track_number.map(|number| number.to_string()))
                        .into_any_element();
                    let row = self.detail_track_row(
                        [
                            "album-detail-track",
                            "album-detail-file-status",
                            "album-detail-track-tags",
                        ],
                        index,
                        track,
                        leading,
                        cx,
                    );
                    disc_header.into_iter().chain([row])
                })
                .collect::<Vec<_>>(),
        );

        v_flex()
            .flex_1()
            .overflow_hidden()
            .child(
                div()
                    .id("album-detail-scroll")
                    .size_full()
                    .overflow_y_scroll()
                    .track_scroll(&self.scroll.page)
                    .child(
                        catalog_gutters(v_flex().w_full())
                            .py(px(12.))
                            .gap_4()
                            .child(div().px(px(12.)).child(back_button))
                            .child(div().px(px(12.)).child(album_header))
                            .child(tracks),
                    ),
            )
            .into_any_element()
    }
}

/// The header before a disc's tracks. `position` is the disc's place in
/// the album.
fn disc_header(disc: &tape_app::AlbumDiscViewModel, position: usize) -> gpui::AnyElement {
    let t = theme();
    let label = match disc.number {
        Some(number) => format!("Disc {number}"),
        None => "No disc number".to_owned(),
    };
    div()
        .w_full()
        .px(px(12.))
        .pb(px(8.))
        .when(position > 0, |header| header.mt_6())
        .border_b_1()
        .border_color(t.border)
        .font_weight(gpui::FontWeight::SEMIBOLD)
        .text_color(t.text_secondary)
        .child(label)
        .into_any_element()
}
