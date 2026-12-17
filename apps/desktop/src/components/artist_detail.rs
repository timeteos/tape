//! Artist detail with selectable artist metadata, clickable album headers,
//! and album-style numbered track rows.

use gpui::prelude::*;
use gpui::{Context, MouseButton, ScrollHandle, div, px};
use tape_app::{AlbumViewModel, ArtistViewModel, Page};

use crate::components::detail_header::{detail_header, header_image, is_banner, title_text};
use crate::components::rail::catalog_gutters;
use crate::components::selectable_text::selectable_text;
use crate::components::ui::{artwork, h_flex, v_flex};
use crate::helpers::with_year;
use crate::root::TapeRoot;
use crate::theme::theme;

const ARTIST_ALBUM_COVER_SIZE: f32 = 112.;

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

        let size = artist.artwork().map(|artwork| artwork.size);
        let banner = is_banner(size);
        let image = header_image("artist-image", artist.artwork(), size, compact).on_mouse_down(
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
                    .child(title_text(
                        "artist-name",
                        artist.name.clone(),
                        compact && !banner,
                    ))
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
            .children(self.render_detail_files(
                "artist-files",
                &page,
                &artist.name,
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
                            .gap_6()
                            .child(detail_header(compact, banner, image, text))
                            .children(artist.albums.iter().enumerate().map(|(index, album)| {
                                let first_row = artist.albums[..index]
                                    .iter()
                                    .map(|before| before.tracks.len())
                                    .sum();
                                self.render_artist_album(
                                    index, first_row, album, &page, compact, cx,
                                )
                            })),
                    ),
            )
            .into_any_element()
    }

    /// `first_row`: the place in the page of the album's first track row.
    /// In the panel (`compact`), the album goes to its edges, as the album
    /// view does: the cover is square-cornered there.
    fn render_artist_album(
        &self,
        index: usize,
        first_row: usize,
        album: &AlbumViewModel,
        page: &Page,
        compact: bool,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        let t = theme();
        let cover_art = artwork(album.artwork.as_ref(), gpui::ObjectFit::Cover, move || {
            div()
                .w(px(ARTIST_ALBUM_COVER_SIZE))
                .h(px(ARTIST_ALBUM_COVER_SIZE))
                .flex_none()
                .when(!compact, |cover| cover.rounded_md())
        });

        // A compilation can include tracks by other artists outside this page.
        let available = self.catalog_view.availability().map(|reports| {
            album
                .tracks
                .iter()
                .filter(|track| track.blob.is_some_and(|id| reports.blobs.contains(&id)))
                .count()
        });
        let count = available.map_or_else(
            || format!("{} tracks", album.tracks.len()),
            |n| format!("{n}/{} tracks", album.tracks.len()),
        );
        let cover_album_id = album.id.clone();
        let cover_album_name = album.name.clone();
        let title_album_id = album.id.clone();
        let title_album_name = album.name.clone();

        let cover_button = div()
            .id(("artist-album-cover", index))
            .flex_none()
            .when(!compact, |cover| cover.rounded_md())
            .cursor_pointer()
            .hover(|style| style.opacity(0.82))
            .child(cover_art)
            .on_click(cx.listener(move |this, _, _, cx| {
                this.open_detail(Page::Album(cover_album_id.clone()), &cover_album_name, cx);
            }));

        let title_button = div()
            .id(("artist-album-title", index))
            .cursor_pointer()
            .font_weight(gpui::FontWeight::SEMIBOLD)
            .text_base()
            .text_color(t.text_primary)
            .hover(|style| style.text_color(theme().accent).underline())
            .child(album.name.clone())
            .on_click(cx.listener(move |this, _, _, cx| {
                this.open_detail(Page::Album(title_album_id.clone()), &title_album_name, cx);
            }));

        v_flex()
            .id(("artist-album", index))
            .w_full()
            .gap_3()
            .child(
                h_flex().gap_4().items_center().child(cover_button).child(
                    v_flex()
                        .flex_1()
                        .min_w_0()
                        .when(compact, |meta| meta.pr(px(12.)))
                        .gap_1()
                        .child(h_flex().child(title_button))
                        .child(
                            div()
                                .text_sm()
                                .text_color(t.text_muted)
                                .child(selectable_text(
                                    ("artist-album-meta", index),
                                    with_year(count, album.year),
                                )),
                        ),
                ),
            )
            .child(self.render_artist_track_rows(first_row, album, page, cx))
            .into_any_element()
    }

    /// The rows of an album's tracks, the first being row `first_row` of the
    /// page: the selection counts the rows of all its albums.
    fn render_artist_track_rows(
        &self,
        first_row: usize,
        album: &AlbumViewModel,
        page: &Page,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        let t = theme();
        v_flex()
            .w_full()
            .children(
                album
                    .tracks
                    .iter()
                    .enumerate()
                    .flat_map(|(index, track)| {
                        let disc_header = album
                            .discs
                            .iter()
                            .position(|disc| disc.tracks.start == index)
                            .map(|position| artist_disc_header(&album.discs[position], position));
                        let leading = div()
                            .w(px(28.))
                            .flex_none()
                            .text_right()
                            .text_color(t.text_muted)
                            .children(track.track_number.map(|number| number.to_string()))
                            .into_any_element();
                        let row = self.detail_track_row(
                            [
                                "artist-detail-track",
                                "artist-detail-file-status",
                                "artist-detail-track-tags",
                            ],
                            first_row + index,
                            track,
                            leading,
                            page,
                            cx,
                        );
                        disc_header.into_iter().chain([row])
                    })
                    .collect::<Vec<_>>(),
            )
            .into_any_element()
    }
}

fn artist_disc_header(disc: &tape_app::AlbumDiscViewModel, position: usize) -> gpui::AnyElement {
    let t = theme();
    let label = match disc.number {
        Some(number) => format!("Disc {number}"),
        None => "No disc number".to_owned(),
    };
    div()
        .w_full()
        .px(px(12.))
        .pb(px(8.))
        .when(position > 0, |header| header.mt_4())
        .border_b_1()
        .border_color(t.border)
        .font_weight(gpui::FontWeight::SEMIBOLD)
        .text_color(t.text_secondary)
        .child(label)
        .into_any_element()
}
