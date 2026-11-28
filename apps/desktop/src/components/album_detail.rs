//! Album detail with selectable header metadata.

use gpui::prelude::*;
use gpui::{Context, div, px};
use tape_app::{
    AlbumViewModel, AppCommand, CatalogViewModel, DownloadScope, Page, PlaybackCommand, QueueSource,
};

use crate::components::metadata_editor::EditorOrigin;
use crate::components::rail::catalog_gutters;
use crate::components::selectable_text::selectable_text;
use crate::components::side_panel::DetailView;
use crate::components::tooltip::Tooltip;
use crate::components::track_list::artwork;
use crate::components::ui::{h_flex, link_button, v_flex};
use crate::helpers::{format_total_duration, tracks_text};
use crate::root::TapeRoot;
use crate::theme::theme;

/// The album's cover, in pixels: the size of its thumbnail.
pub(super) const ALBUM_ARTWORK_SIZE: f32 = 256.;

/// The width the album's text and play buttons need, in pixels.
const TEXT_MIN_WIDTH: f32 = 172.;

impl TapeRoot {
    pub(crate) fn render_album_detail(&self, cx: &mut Context<Self>) -> gpui::AnyElement {
        let album = match &self.catalog_view {
            CatalogViewModel::Album { album, .. } => album,
            _ => return div().into_any_element(),
        };
        self.render_album(album, DetailView::Page, cx)
    }

    /// The album body shared by the catalog page and the side panel.
    pub(crate) fn render_album(
        &self,
        album: &AlbumViewModel,
        view: DetailView,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        let t = theme();
        let in_panel = view.in_panel();
        let compact = view.is_compact();
        let panel_page = in_panel.then(|| Page::Album(album.id.clone()));
        let scroll = if in_panel {
            &self.side_panel.scroll
        } else {
            &self.scroll.page
        };

        let artwork = artwork(
            album.artwork_path.clone(),
            gpui::ObjectFit::Cover,
            move || {
                div()
                    .when(compact, |cover| cover.w_full().aspect_ratio(1.))
                    .when(!compact, |cover| {
                        cover.size(px(ALBUM_ARTWORK_SIZE)).rounded_lg()
                    })
                    .flex_none()
                    .text_xl()
            },
        );
        let artwork = div()
            .id("album-cover")
            // In the panel, the cover keeps its size beside the text (which
            // takes the line's free space), and fills the panel's width when
            // the text wraps under it: alone on its line, it gets all of it.
            .when(compact, |cover| {
                cover
                    .flex_grow(1.)
                    .flex_basis(px(ALBUM_ARTWORK_SIZE))
                    .max_w_full()
            })
            .when(!compact, |cover| cover.flex_none())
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

        let duration_ms: u64 = album
            .tracks
            .iter()
            .filter_map(|track| track.duration_ms)
            .sum();
        let mut meta = Vec::with_capacity(3);
        meta.extend(album.year.map(|year| year.to_string()));
        meta.push(tracks_text(album.tracks.len()));
        if duration_ms > 0 {
            meta.push(format_total_duration(duration_ms / 1_000));
        }

        let actions = h_flex()
            .flex_wrap()
            .ml(px(-6.))
            .when(
                album.files.local > 0 && self.tracklist_view.total_count > 0,
                |row| {
                    let has_queue = self.tracklist_view.queue_len > 0;
                    row.children(
                        [(true, "Play next"), (false, "Add to queue")]
                            .into_iter()
                            .filter(|(next, _)| *next || has_queue)
                            .map(|(next, label)| {
                                let id = album.id.clone();
                                link_button(
                                    ("album-queue", next as usize),
                                    label,
                                    Some(Box::new(cx.listener(move |this, _, _, cx| {
                                        let source = QueueSource::Albums(vec![id.clone()]);
                                        this.dispatch(AppCommand::Playback(if next {
                                            PlaybackCommand::PlayNext(source)
                                        } else {
                                            PlaybackCommand::AddToQueue(source)
                                        }));
                                        cx.notify();
                                    }))),
                                )
                            }),
                    )
                },
            )
            .child({
                let id = album.id.clone();
                let tracks: Vec<_> = album.tracks.iter().map(|t| t.id.clone()).collect();
                link_button(
                    "album-edit",
                    "Edit album",
                    Some(Box::new(cx.listener(move |this, _, window, cx| {
                        this.open_metadata_editor(
                            tracks.clone(),
                            EditorOrigin::Album {
                                id: id.clone(),
                                in_panel,
                            },
                            window,
                            cx,
                        );
                        cx.notify();
                    }))),
                )
            });

        let details = v_flex()
            .when(compact, |text| {
                // Grows far more than the cover beside it, see the cover.
                text.flex_grow(1000.)
                    .flex_basis(px(TEXT_MIN_WIDTH + 24.))
                    .min_w_0()
                    .max_w_full()
                    .px(px(12.))
                    .py(px(12.))
            })
            .justify_center()
            .gap_3()
            .child(
                v_flex()
                    .gap(px(2.))
                    .child(
                        div()
                            .when(compact, |title| title.pr(px(28.)))
                            .text_2xl()
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .text_color(t.text_primary)
                            .child(selectable_text("album-title", album.name.clone())),
                    )
                    .child(
                        div()
                            .text_base()
                            .font_weight(gpui::FontWeight::MEDIUM)
                            .text_color(t.text_primary)
                            .child(selectable_text("album-artist", album.artist_name.clone())),
                    )
                    .child(
                        div()
                            .text_sm()
                            .text_color(t.text_muted)
                            .child(selectable_text("album-meta", meta.join(" · "))),
                    ),
            )
            .children(self.render_collection_files(
                "album-files",
                DownloadScope::Albums(vec![album.id.clone()]),
                format!("\"{}\"", album.name),
                &album.files,
                cx,
            ))
            .child(self.render_play_buttons(
                "album-play",
                album.files.local > 0,
                panel_page.as_ref(),
                cx,
            ))
            .child(actions);

        // Wrap the details below the cover when the panel gets narrow.
        let album_header = div()
            .w_full()
            .flex()
            .when(!compact, |header| header.px(px(12.)).gap_4())
            .when(compact, |header| header.flex_wrap().gap_y(px(4.)))
            .child(artwork)
            .child(details);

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
                        panel_page.as_ref(),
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
                    .track_scroll(scroll)
                    .child(
                        v_flex()
                            .w_full()
                            .when(!compact, |body| catalog_gutters(body).py(px(12.)))
                            // In the panel, the tracks start right under the cover.
                            .when(compact, |body| body.pb(px(12.)))
                            .when(!compact, |body| body.gap_4())
                            .when(!compact, |body| {
                                body.child(div().px(px(12.)).child(Self::detail_back_button(
                                    "album-detail-back",
                                    view,
                                    cx,
                                )))
                            })
                            .child(album_header)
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
