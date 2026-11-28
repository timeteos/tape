//! Artist detail with selectable artist and album headings.

use gpui::prelude::*;
use gpui::{ClickEvent, Context, div, px};
use tape_app::{
    AlbumViewModel, ArtistViewModel, CatalogViewModel, DownloadScope, Page, TrackRowViewModel,
};

use crate::components::metadata_editor::{ArtistRenameOrigin, EditorOrigin};
use crate::components::rail::catalog_gutters;
use crate::components::selectable_text::selectable_text;
use crate::components::side_panel::DetailView;
use crate::components::track_list::artwork;
use crate::components::ui::{h_flex, link_button, secondary_button, v_flex};
use crate::helpers::with_year;
use crate::root::TapeRoot;
use crate::theme::theme;

impl TapeRoot {
    pub(crate) fn render_artist_detail(&self, cx: &mut Context<Self>) -> gpui::AnyElement {
        let artist = match &self.catalog_view {
            CatalogViewModel::Artist { artist, .. } => artist,
            _ => return div().into_any_element(),
        };

        self.render_artist(artist, DetailView::Page, cx)
    }

    pub(crate) fn render_artist(
        &self,
        artist: &ArtistViewModel,
        view: DetailView,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        let t = theme();
        let in_panel = view.in_panel();
        let compact = view.is_compact();
        let panel_page = in_panel.then(|| Page::Artist(artist.id.clone()));
        let scroll = if in_panel {
            &self.side_panel.scroll
        } else {
            &self.scroll.page
        };
        let track_count: usize = artist.albums.iter().map(|album| album.tracks.len()).sum();

        let name = artist.name.clone();
        let id = artist.id.clone();
        let header = v_flex()
            .w_full()
            .gap_3()
            .child(
                v_flex()
                    .gap(px(2.))
                    .child(
                        div()
                            .when(compact, |name| name.pr(px(28.)))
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
                    ),
            )
            .children(self.render_collection_files(
                "artist-files",
                DownloadScope::Artists(vec![artist.id.clone()]),
                format!("\"{}\"", artist.name),
                &artist.files,
                cx,
            ))
            .child(self.render_play_buttons(
                "artist-play",
                artist.files.local > 0,
                panel_page.as_ref(),
                cx,
            ))
            .child(h_flex().when(id.0 != "unknown-artist", |this| {
                this.child(secondary_button(
                    "artist-rename",
                    "Rename artist…",
                    Some(Box::new(cx.listener(
                        move |this, _: &ClickEvent, window, cx| {
                            this.open_metadata_editor(
                                Vec::new(),
                                EditorOrigin::Artist {
                                    source: ArtistRenameOrigin::Detail {
                                        id: id.clone(),
                                        in_panel,
                                    },
                                    name: name.clone(),
                                },
                                window,
                                cx,
                            );
                        },
                    ))),
                ))
            }));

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
                            .when(compact, |body| body.px(px(12.)))
                            .py(px(24.))
                            .gap_4()
                            .when(!compact, |body| {
                                body.child(Self::detail_back_button("artist-detail-back", view, cx))
                            })
                            .child(header)
                            .children(artist.albums.iter().enumerate().map(|(index, album)| {
                                let first_row = artist.albums[..index]
                                    .iter()
                                    .map(|before| before.tracks.len())
                                    .sum();
                                self.render_artist_album(
                                    index,
                                    first_row,
                                    album,
                                    panel_page.as_ref(),
                                    cx,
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
        panel_page: Option<&Page>,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        let t = theme();
        let artwork = artwork(album.artwork_path.clone(), gpui::ObjectFit::Cover, || {
            div().w(px(64.)).h(px(64.)).flex_none().rounded_md()
        });

        let album_id = album.id.clone();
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
                        .when(panel_page.is_some(), |header| {
                            header.child(link_button(
                                ("artist-open-album", index),
                                "Open album",
                                Some(Box::new(cx.listener(move |this, _, _, cx| {
                                    this.open_detail(Page::Album(album_id.clone()), cx);
                                }))),
                            ))
                        }),
                ),
            )
            .child(self.render_artist_track_rows(first_row, &album.tracks, panel_page, cx))
            .into_any_element()
    }

    /// The rows of an album's tracks, the first being row `first_row` of the
    /// page: the selection counts the rows of all its albums.
    fn render_artist_track_rows(
        &self,
        first_row: usize,
        tracks: &[TrackRowViewModel],
        panel_page: Option<&Page>,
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
                    panel_page,
                    cx,
                )
            }))
            .into_any_element()
    }
}
