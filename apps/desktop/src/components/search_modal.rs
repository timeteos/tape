use gpui::prelude::*;
use gpui::{FontWeight, MouseButton, ObjectFit, Pixels, Window, div, px};
use tape_app::{Artwork, SearchResultViewModel};

use crate::components::now_playing::NowPlaying;
use crate::components::ui::{
    artwork_img, card, dialog_footer, dialog_header, h_flex, icon, modal_card, modal_layer,
    modal_layer_at, mono, primary_button, secondary_button, v_flex,
};
use crate::icons::Icon;
use crate::root::TapeRoot;
use crate::root::overlays::{NewTag, SearchPalette};
use crate::theme::theme;

/// The tallest the palette gets.
const PALETTE_HEIGHT: f32 = 500.;
/// The least space over the palette.
const PALETTE_MARGIN: f32 = 16.;

/// Where the palette's top edge is: where it would be if centered at its
/// tallest, so that the input stays still as the rows come and go.
fn palette_top(window_height: Pixels) -> Pixels {
    ((window_height - px(PALETTE_HEIGHT)) / 2.).max(px(PALETTE_MARGIN))
}

fn format_track_duration(seconds: u32) -> Option<String> {
    (seconds > 0).then(|| format!("{}:{:02}", seconds / 60, seconds % 60))
}

fn cover_box(
    artwork: Option<&Artwork>,
    size: f32,
    radius: f32,
    fallback_icon_size: f32,
) -> gpui::AnyElement {
    let t = theme();
    let fallback = move || {
        div()
            .size(px(size))
            .rounded(px(radius))
            .bg(t.artwork_fallback_bg)
            .flex()
            .items_center()
            .justify_center()
            .child(icon(
                Icon::Waveform,
                fallback_icon_size,
                t.artwork_fallback_text,
            ))
            .into_any_element()
    };
    // The image rounds its own corners. A rounded `overflow_hidden` wrapper
    // here would nest a clip inside the scrolling list, and for rows scrolled
    // out of the list gpui snaps the empty intersection to a 1px strip that
    // leaks a line of the cover below the palette.
    match artwork {
        Some(artwork) => div()
            .flex_none()
            .size(px(size))
            .child(artwork_img(artwork, move |image| {
                image
                    .rounded(px(radius))
                    .object_fit(ObjectFit::Cover)
                    .with_fallback(fallback)
            }))
            .into_any_element(),
        None => fallback(),
    }
}

fn join_detail(parts: &[Option<&str>]) -> String {
    let mut out = String::new();
    for part in parts.iter().flatten() {
        if !part.is_empty() {
            out.push_str(" · ");
            out.push_str(part);
        }
    }
    out
}

impl TapeRoot {
    /// The search palette: an input over the artists, albums and tracks the
    /// typed text finds. Enter, Up and Down are handled in `input.rs`.
    pub(crate) fn render_search_modal(
        &self,
        search: &SearchPalette,
        window: &Window,
        cx: &mut gpui::Context<Self>,
    ) -> gpui::AnyElement {
        let t = theme();
        let input_empty = search.input.read(cx).text().is_empty();
        let results = self.visible_search_items(search, input_empty);
        let showing_history = input_empty && !results.is_empty();
        let list = v_flex()
            .id("search-palette-list")
            .flex_1()
            .min_h_0()
            .max_h(px(440.))
            .py(px(6.))
            .px(px(6.))
            .overflow_y_scroll()
            .track_scroll(&search.scroll)
            .children(results.iter().enumerate().map(|(ix, item)| {
                let playing = match item {
                    SearchResultViewModel::Track(track) => self.now_playing(&track.id),
                    _ => None,
                };
                Self::render_search_row(search, ix, item, playing, cx)
            }));

        let card = modal_card(550.)
            .child(
                h_flex()
                    .w_full()
                    .min_h(px(44.))
                    .flex_none()
                    .px(px(12.))
                    .gap_2()
                    .child(icon(Icon::MagnifyingGlass, 14., t.icon_muted))
                    .child(div().flex_1().min_w_0().child(search.input.clone())),
            )
            .when(!results.is_empty(), |card| {
                card.child(div().flex_none().h(px(1.)).bg(t.divider))
                    .when(showing_history, |card| {
                        card.child(
                            h_flex()
                                .w_full()
                                .flex_none()
                                .justify_between()
                                .px(px(16.))
                                .pt(px(8.))
                                .pb(px(2.))
                                .child(
                                    div()
                                        .text_xs()
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(t.text_faint)
                                        .child("Recent"),
                                )
                                .child(
                                    div()
                                        .id("clear-search-history")
                                        .text_xs()
                                        .text_color(t.text_muted)
                                        .hover(|s| s.text_color(t.text_primary))
                                        .cursor_pointer()
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.clear_search_history(cx);
                                        }))
                                        .child("Clear"),
                                ),
                        )
                    })
                    .child(list)
            });

        modal_layer_at(
            "search-modal-backdrop",
            card,
            Some(Box::new(cx.listener(|this, _, window, cx| {
                this.close_overlay(window, cx);
            }))),
            Some(palette_top(window.viewport_size().height)),
        )
    }

    fn render_search_row(
        search: &SearchPalette,
        ix: usize,
        item: &SearchResultViewModel,
        playing: Option<NowPlaying>,
        cx: &mut gpui::Context<Self>,
    ) -> gpui::AnyElement {
        let t = theme();
        let selected = search.selected == Some(ix);

        let (row_height, leading, name, kind_label, detail_rest, trailing) = match item {
            SearchResultViewModel::Artist(artist) => {
                let fallback = move || {
                    let t = theme();
                    div()
                        .size(px(36.))
                        .rounded_full()
                        .bg(t.bg_muted)
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(icon(Icon::Person, 18., t.icon_muted))
                        .into_any_element()
                };
                let badge = match &artist.artwork {
                    Some(artwork) => div()
                        .flex_none()
                        .size(px(36.))
                        .child(artwork_img(artwork, move |image| {
                            image
                                .rounded_full()
                                .object_fit(ObjectFit::Cover)
                                .with_fallback(fallback)
                        }))
                        .into_any_element(),
                    None => fallback(),
                };
                let chevron = Some(icon(Icon::ChevronRight, 14., t.icon_muted));
                (
                    50.,
                    badge,
                    artist.name.clone(),
                    "Artist",
                    String::new(),
                    chevron,
                )
            }
            SearchResultViewModel::Album(album) => {
                let cover = cover_box(album.artwork.as_ref(), 44., 3., 18.);
                let year = album.year.map(|y| y.to_string());
                let rest = join_detail(&[Some(album.artist.as_str()), year.as_deref()]);
                let chevron = Some(icon(Icon::ChevronRight, 14., t.icon_muted));
                (60., cover, album.title.clone(), "Album", rest, chevron)
            }
            SearchResultViewModel::Track(track) => {
                let cover = cover_box(track.artwork.as_ref(), 28., 2., 13.);
                let cover = match playing {
                    Some(mark) => div()
                        .relative()
                        .flex_none()
                        .child(cover)
                        .child(mark.over_artwork(28., px(2.)))
                        .into_any_element(),
                    None => cover,
                };
                let rest = join_detail(&[Some(track.artist.as_str()), track.album.as_deref()]);
                let duration = format_track_duration(track.duration_seconds).map(|duration| {
                    mono(div())
                        .flex_none()
                        .text_xs()
                        .text_color(t.text_faint)
                        .child(duration)
                        .into_any_element()
                });
                (44., cover, track.title.clone(), "Track", rest, duration)
            }
        };

        let slot = div()
            .w(px(44.))
            .h(px(44.))
            .flex_none()
            .flex()
            .items_center()
            .justify_center()
            .child(leading);

        let text = v_flex()
            .flex_1()
            .min_w_0()
            .gap(px(2.))
            .child(
                div()
                    .text_sm()
                    .text_color(t.text_primary)
                    .truncate()
                    .child(name),
            )
            .child(
                h_flex()
                    .min_w_0()
                    .text_xs()
                    .overflow_hidden()
                    .child(div().flex_none().text_color(t.text_faint).child(kind_label))
                    .when(!detail_rest.is_empty(), |d| {
                        d.child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .text_color(t.text_muted)
                                .child(detail_rest),
                        )
                    }),
            );

        h_flex()
            .id(("search-row", ix))
            .h(px(row_height))
            .px(px(10.))
            .flex_none()
            .gap(px(12.))
            .rounded(px(2.))
            .cursor_pointer()
            .when(selected, |d| d.bg(t.track_bg_hover))
            .on_hover(cx.listener(move |this, hovered: &bool, _, cx| {
                if let Some(search) = this.search_mut()
                    && *hovered
                    && search.selected != Some(ix)
                {
                    search.selected = Some(ix);
                    cx.notify();
                }
            }))
            .on_click(cx.listener(move |this, _, window, cx| {
                this.activate_search_row(ix, window, cx);
            }))
            .on_mouse_down(
                MouseButton::Middle,
                cx.listener(move |this, _, _, cx| {
                    this.play_search_row_next(ix, cx);
                    cx.notify();
                }),
            )
            .child(slot)
            .child(text)
            .children(trailing)
            .into_any_element()
    }

    pub(crate) fn render_new_tag_modal(
        &self,
        new_tag: &NewTag,
        cx: &mut gpui::Context<Self>,
    ) -> gpui::AnyElement {
        let card = card(420.)
            .child(dialog_header("New tag", None::<&str>, None))
            .child(
                div()
                    .id("new-tag-input")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .child(new_tag.input.clone()),
            )
            .child(dialog_footer(
                None,
                [
                    secondary_button(
                        "cancel-new-tag",
                        "Cancel",
                        Some(Box::new(cx.listener(|this, _, window, cx| {
                            this.close_overlay(window, cx)
                        }))),
                    ),
                    primary_button(
                        "create-new-tag",
                        "Create",
                        Some(Box::new(cx.listener(|this, _, window, cx| {
                            this.apply_new_tag(window, cx);
                            cx.notify();
                        }))),
                    ),
                ],
            ));

        modal_layer(
            "new-tag-modal-backdrop",
            card,
            Some(Box::new(cx.listener(|this, _, window, cx| {
                this.close_overlay(window, cx)
            }))),
        )
    }
}

#[cfg(test)]
mod tests;
