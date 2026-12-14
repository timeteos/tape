//! Album detail with selectable header metadata.

use gpui::prelude::*;
use gpui::{Context, MouseButton, ScrollHandle, div, px};
use tape_app::{AlbumViewModel, DownloadScope, Page};

use crate::components::detail_header::{detail_header, header_image, title_text};
use crate::components::rail::catalog_gutters;
use crate::components::selectable_text::selectable_text;
use crate::components::tooltip::Tooltip;
use crate::components::ui::{h_flex, v_flex};
use crate::helpers::{format_total_duration, tracks_text};
use crate::root::TapeRoot;
use crate::theme::theme;

impl TapeRoot {
    /// The album drawn in the side panel, `compact` beside the listing.
    pub(crate) fn render_album(
        &self,
        album: &AlbumViewModel,
        scroll: &ScrollHandle,
        compact: bool,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        let t = theme();
        let page = Page::Album(album.id.clone());

        let image = header_image("album-cover", album.artwork.as_ref(), None, compact)
            .on_mouse_down(
                MouseButton::Right,
                Self::collection_context_menu_opener(
                    page.clone(),
                    &album.name,
                    album.files,
                    true,
                    cx.entity(),
                ),
            )
            .when_some(album.cover, |cover, blob| {
                // The viewer shows the most there is until it has the original.
                let thumbnail = album
                    .artwork
                    .as_ref()
                    .and_then(|artwork| artwork.path(u32::MAX))
                    .map(std::path::Path::to_path_buf);
                cover
                    .cursor_pointer()
                    .tooltip(Tooltip::builder("View cover".into(), Vec::new()))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.open_cover_viewer(blob, thumbnail.clone(), window, cx);
                    }))
            });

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

        let artist = match album.artist_id.clone() {
            Some(artist_id) => h_flex()
                .child(
                    div()
                        .id("album-artist-link")
                        .cursor_pointer()
                        .hover(|style| style.text_color(theme().accent).underline())
                        .child(album.artist_name.clone())
                        .on_click({
                            let name = album.artist_name.clone();
                            cx.listener(move |this, _, _, cx| {
                                this.open_detail(Page::Artist(artist_id.clone()), &name, cx);
                            })
                        }),
                )
                .into_any_element(),
            None => selectable_text("album-artist", album.artist_name.clone()).into_any_element(),
        };

        let text = v_flex()
            .child(
                v_flex()
                    .gap(px(2.))
                    .child(title_text("album-title", album.name.clone(), compact))
                    .child(
                        div()
                            .text_base()
                            .font_weight(gpui::FontWeight::MEDIUM)
                            .text_color(t.text_primary)
                            .child(artist),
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
            .child(self.render_detail_actions(
                "album-actions",
                page.clone(),
                album.name.clone(),
                album.files,
                cx,
            ));
        let album_header = detail_header(compact, false, image, text);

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
                        &page,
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
