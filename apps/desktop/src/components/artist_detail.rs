//! Artist detail with selectable artist and album headings.

use gpui::prelude::*;
use gpui::{ClickEvent, Context, div, px};
use tape_app::{AlbumViewModel, CatalogViewModel, DownloadScope, TrackRowViewModel};

use crate::components::metadata_editor::{ArtistRenameOrigin, EditorOrigin};
use crate::components::rail::catalog_gutters;
use crate::components::selectable_text::selectable_text;
use crate::components::track_list::artwork;
use crate::components::ui::{h_flex, secondary_button, v_flex};
use crate::helpers::with_year;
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
        let back_button = Self::detail_back_button("artist-detail-back", cx);

        let name = artist.name.clone();
        let id = artist.id.clone();
        let header = v_flex()
            .w_full()
            .gap_1()
            .child(
                div()
                    .text_2xl()
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .text_color(t.text_primary)
                    .child(selectable_text("artist-name", artist.name.clone())),
            )
            .child(
                div()
                    .text_sm()
                    .text_color(t.text_muted)
                    .child(selectable_text(
                        "artist-counts",
                        format!("{} albums · {track_count} tracks", artist.albums.len()),
                    )),
            )
            .child(div().py(px(4.)).child(self.render_play_buttons(
                "artist-play",
                artist.files.local > 0,
                cx,
            )))
            .child(h_flex().when(id.0 != "unknown-artist", |this| {
                this.child(secondary_button(
                    "artist-rename",
                    "Rename artist…",
                    Some(Box::new(cx.listener(
                        move |this, _: &ClickEvent, window, cx| {
                            this.open_metadata_editor(
                                Vec::new(),
                                EditorOrigin::Artist {
                                    source: ArtistRenameOrigin::Page(id.clone()),
                                    name: name.clone(),
                                },
                                window,
                                cx,
                            );
                        },
                    ))),
                ))
            }))
            .children(self.render_collection_files(
                "artist-files",
                DownloadScope::Artist(artist.id.clone()),
                format!("\"{}\"", artist.name),
                &artist.files,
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
                    .track_scroll(&self.scroll.page)
                    .child(
                        catalog_gutters(v_flex().w_full())
                            .py(px(24.))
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
        let artwork = artwork(album.artwork_path.clone(), gpui::ObjectFit::Cover, || {
            div().w(px(64.)).h(px(64.)).flex_none().rounded_md()
        });

        v_flex()
            .id(("artist-album", index))
            .w_full()
            .gap_2()
            .child(
                h_flex().gap_3().child(artwork).child(
                    v_flex()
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
                        ),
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
                    cx,
                )
            }))
            .into_any_element()
    }
}
