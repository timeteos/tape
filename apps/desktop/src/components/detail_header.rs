//! The header of an album or an artist: an image beside the text, the
//! actions under it. A wide artist photo is a banner above the text instead.

use gpui::prelude::*;
use gpui::{App, ClickEvent, Context, Div, ElementId, ObjectFit, Stateful, Window, div, px};
use tape_app::{Artwork, CollectionFiles, ImageSize, Page};

use crate::components::selectable_text::selectable_text;
use crate::components::ui::{Key, StripForm, artwork, artwork_anchored, h_flex, key_strip, v_flex};
use crate::icons::Icon;
use crate::root::{Collections, TapeRoot};

/// The image's size beside the text, in pixels: that of an album's thumbnail.
pub(crate) const IMAGE_SIZE: f32 = 256.;

/// The width the text and play buttons need, in pixels.
const TEXT_MIN_WIDTH: f32 = 172.;

/// The width over height from which a photo is wide enough to be a banner.
const BANNER_MIN_RATIO: f32 = 1.4;

/// The width in pixels from which a wide photo is a banner: spanning the
/// header, it is drawn several times bigger than beside the text, so with
/// fewer pixels it would be blurry.
const BANNER_MIN_WIDTH: u32 = 800;

/// A banner is at most this high, in pixels.
const BANNER_MAX_HEIGHT: f32 = 360.;

/// Whether a photo of `size` (when known) is a banner above the text rather
/// than an image beside it.
pub(crate) fn is_banner(size: Option<ImageSize>) -> bool {
    size.is_some_and(|size| size.ratio() >= BANNER_MIN_RATIO && size.width >= BANNER_MIN_WIDTH)
}

/// The image slot: `cover` in the frame of an album's cover, or its fallback
/// (as an album without cover). In `compact` it fills the panel's width when
/// the text wraps under it, and keeps its size beside the text otherwise.
/// With the `photo` size known (an artist's), the image shows the top of the
/// photo rather than its centre, and a [banner](is_banner) is a 2:1 frame as
/// wide as the header.
pub(crate) fn header_image(
    id: &'static str,
    cover: Option<&Artwork>,
    photo: Option<ImageSize>,
    compact: bool,
) -> Stateful<Div> {
    let banner = is_banner(photo);
    let frame = move || {
        div()
            .when(banner, |frame| {
                frame
                    .w_full()
                    // Without a max width, Taffy turns the max height into
                    // one through the ratio: 720 px.
                    .max_w_full()
                    .aspect_ratio(2.)
                    .max_h(px(BANNER_MAX_HEIGHT))
                    .when(!compact, |frame| frame.rounded_lg())
            })
            .when(!banner && compact, |frame| frame.w_full().aspect_ratio(1.))
            .when(!banner && !compact, |frame| {
                frame.size(px(IMAGE_SIZE)).rounded_lg()
            })
            .flex_none()
            .text_xl()
    };
    let image = match photo {
        Some(photo) => artwork_anchored(cover, photo.ratio(), frame),
        None => artwork(cover, ObjectFit::Cover, frame),
    };
    div()
        .id(id)
        .when(banner, |slot| slot.w_full())
        .when(!banner && compact, |slot| {
            slot.flex_grow(1.).flex_basis(px(IMAGE_SIZE)).max_w_full()
        })
        .when(!banner && !compact, |slot| slot.flex_none())
        .child(image)
}

/// The image beside `text`, which wraps under it when the panel is narrow;
/// under the image when it is a `banner`.
pub(crate) fn detail_header(compact: bool, banner: bool, image: Stateful<Div>, text: Div) -> Div {
    if banner {
        return v_flex()
            .w_full()
            .when(!compact, |header| header.gap_3())
            .when(compact, |header| header.gap_y(px(4.)))
            .child(image)
            .child(text.gap_3().when(compact, |text| text.p(px(12.))));
    }
    let text = text.justify_center().gap_3().when(compact, |text| {
        // Grows far more than the image beside it, see `header_image`.
        text.flex_grow(1000.)
            .flex_basis(px(TEXT_MIN_WIDTH + 24.))
            .min_w_0()
            .max_w_full()
            .p(px(12.))
    });
    div()
        .w_full()
        .flex()
        .when(!compact, |header| header.gap_4())
        .when(compact, |header| header.flex_wrap().gap_y(px(4.)))
        .child(image)
        .child(text)
}

/// A header's title, selectable. In `compact`, it keeps clear of the
/// panel's Back and Close at the top right.
pub(crate) fn title_text(id: &'static str, text: String, compact: bool) -> Div {
    div()
        .when(compact, |title| title.pr(px(52.)))
        .text_2xl()
        .font_weight(gpui::FontWeight::SEMIBOLD)
        .text_color(crate::theme::theme().text_primary)
        .child(selectable_text(id, text))
}

/// The button beside Play and Shuffle that opens the menu of what is shown,
/// the same as a right click on it.
pub(crate) fn more_button(
    id: impl Into<ElementId>,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> Div {
    key_strip(
        StripForm::Bordered,
        [Key::new(id, Some(Box::new(on_click)))
            .icon(Icon::Ellipsis)
            .tooltip("More")],
    )
}

impl TapeRoot {
    pub(crate) fn render_detail_files(
        &self,
        id: &'static str,
        page: &Page,
        name: &str,
        files: &CollectionFiles,
        cx: &mut Context<Self>,
    ) -> Option<gpui::AnyElement> {
        let Some(reports) = self.catalog_view.availability() else {
            return self.render_collection_files(
                id,
                Collections::of(page).scope(),
                format!("\"{name}\""),
                files,
                cx,
            );
        };
        let count = match page {
            Page::Album(id) => reports.albums.get(id),
            Page::Artist(id) => reports.artists.get(id),
        }
        .copied()
        .unwrap_or_default();
        let device = self.remote_player_name()?;
        Some(
            h_flex()
                .gap_2()
                .text_xs()
                .text_color(crate::theme::theme().text_secondary)
                .children(crate::components::downloads::collection_badge(
                    count,
                    files.tracks,
                ))
                .child(
                    div()
                        .min_w_0()
                        .truncate()
                        .child(format!("{count}/{} on {device}", files.tracks)),
                )
                .into_any_element(),
        )
    }

    /// Play and Shuffle, and the menu of `page` (`title` its name, `files` its files), for a place that has the
    /// unique `id_prefix`.
    pub(crate) fn render_detail_actions(
        &self,
        id_prefix: &'static str,
        page: Page,
        title: String,
        files: CollectionFiles,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        let playable = if self.remote.device.is_some() {
            self.remote.connected
                && self
                    .catalog_view
                    .availability()
                    .and_then(|reports| match &page {
                        Page::Album(id) => reports.albums.get(id),
                        Page::Artist(id) => reports.artists.get(id),
                    })
                    .is_some_and(|n| *n > 0)
        } else {
            files.local > 0
        };
        let play_page = page.clone();
        let more = more_button(
            (id_prefix, 12usize),
            cx.listener(move |this, event: &ClickEvent, window, cx| {
                this.open_collections_menu(
                    Collections::of(&page),
                    &title,
                    files,
                    event.position(),
                    window,
                    cx,
                );
            }),
        );
        h_flex()
            .flex_wrap()
            .gap_2()
            .child(self.render_play_buttons(id_prefix, playable, Some(&play_page), cx))
            .child(more)
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn photo(width: u32, height: u32) -> Option<ImageSize> {
        Some(ImageSize { width, height })
    }

    #[test]
    fn a_banner_is_a_wide_photo_of_at_least_800_pixels() {
        assert!(is_banner(photo(1400, 1000)));
        assert!(is_banner(photo(800, 400)));
        assert!(!is_banner(photo(1390, 1000)));
        assert!(!is_banner(photo(799, 400)));
        assert!(!is_banner(None));
    }
}
