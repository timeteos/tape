//! Artist detail with selectable artist and album headings.

use gpui::prelude::*;
use gpui::{Context, MouseButton, ScrollHandle, div, px};
use tape_app::{AlbumViewModel, ArtistViewModel, DownloadScope, Page, TrackRowViewModel};

use crate::components::detail_header::{detail_header, header_image, title_text};
use crate::components::rail::catalog_gutters;
use crate::components::selectable_text::selectable_text;
use crate::components::track_list::artwork;
use crate::components::ui::{h_flex, link_button, v_flex};
use crate::helpers::with_year;
use crate::root::TapeRoot;
use crate::theme::theme;

impl TapeRoot {
    /// The artist drawn in the side panel, `compact` beside the listing.
    pub(crate) fn render_artist(
        &self,
        artist: &ArtistViewModel,
        scroll: &ScrollHandle,
        compact: bool,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        let t = theme();
        let page = Page::Artist(artist.id.clone());
        let track_count: usize = artist.albums.iter().map(|album| album.tracks.len()).sum();

        // No image yet: the one of an album without cover.
        let image = header_image("artist-image", None, compact).on_mouse_down(
            MouseButton::Right,
            Self::collection_context_menu_opener(
                page.clone(),
                &artist.name,
                artist.files,
                true,
                cx.entity(),
            ),
        );
        let text = v_flex()
            .child(
                v_flex()
                    .gap(px(2.))
                    .child(title_text("artist-name", artist.name.clone(), compact))
                    .child(
                        div()
                            .text_sm()
                            .text_color(t.text_muted)
                            .child(selectable_text(
                                "artist-counts",
                                format!("{} albums · {track_count} tracks", artist.albums.len()),
                            )),
                    ),
            )
            .children(self.render_collection_files(
                "artist-files",
                DownloadScope::Artists(vec![artist.id.clone()]),
                format!("\"{}\"", artist.name),
                &artist.files,
                cx,
            ))
            .child(self.render_detail_actions(
                "artist-actions",
                page.clone(),
                artist.name.clone(),
                artist.files,
                cx,
            ));

        v_flex()
            .flex_1()
            .overflow_hidden()
            .child(
                div()
                    .id("artist-detail-scroll")
                    .size_full()
                    .overflow_y_scroll()
                    .track_scroll(scroll)
                    .child(
                        v_flex()
                            .w_full()
                            .when(!compact, catalog_gutters)
                            .when(compact, |body| body.pb(px(12.)))
                            .when(!compact, |body| body.py(px(12.)))
                            .gap_4()
                            .child(detail_header(compact, image, text))
                            .children(artist.albums.iter().enumerate().map(|(index, album)| {
                                let first_row = artist.albums[..index]
                                    .iter()
                                    .map(|before| before.tracks.len())
                                    .sum();
                                // In the panel, the image spans the width; the albums keep a margin.
                                div().when(compact, |album| album.px(px(12.))).child(
                                    self.render_artist_album(index, first_row, album, &page, cx),
                                )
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
        page: &Page,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        let t = theme();
        let artwork = artwork(album.artwork_path.clone(), gpui::ObjectFit::Cover, || {
            div().w(px(64.)).h(px(64.)).flex_none().rounded_md()
        });

        let album_id = album.id.clone();
        let album_name = album.name.clone();
        v_flex()
            .id(("artist-album", index))
            .w_full()
            .gap_2()
            .child(
                h_flex().gap_3().child(artwork).child(
                    v_flex()
                        .flex_1()
                        .min_w_0()
                        .gap_1()
                        .child(
                            div()
                                .font_weight(gpui::FontWeight::SEMIBOLD)
                                .text_color(t.text_primary)
                                .child(selectable_text(
                                    ("artist-album-name", index),
                                    album.name.clone(),
                                )),
                        )
                        .child(
                            div()
                                .text_sm()
                                .text_color(t.text_muted)
                                .child(selectable_text(
                                    ("artist-album-meta", index),
                                    with_year(format!("{} tracks", album.tracks.len()), album.year),
                                )),
                        )
                        .child(link_button(
                            ("artist-open-album", index),
                            "Open album",
                            Some(Box::new(cx.listener(move |this, _, _, cx| {
                                this.open_detail(Page::Album(album_id.clone()), &album_name, cx);
                            }))),
                        )),
                ),
            )
            .child(self.render_artist_track_rows(first_row, &album.tracks, page, cx))
            .into_any_element()
    }

    /// The rows of an album's tracks, the first being row `first_row` of the
    /// page: the selection counts the rows of all its albums.
    fn render_artist_track_rows(
        &self,
        first_row: usize,
        tracks: &[TrackRowViewModel],
        page: &Page,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        v_flex()
            .w_full()
            .children(tracks.iter().enumerate().map(|(index, track)| {
                self.detail_track_row(
                    [
                        "artist-detail-track",
                        "artist-detail-file-status",
                        "artist-detail-track-tags",
                    ],
                    first_row + index,
                    track,
                    self.track_row_artwork(track),
                    page,
                    cx,
                )
            }))
            .into_any_element()
    }
}
