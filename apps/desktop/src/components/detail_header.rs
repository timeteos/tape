//! The header of an album or an artist: an image beside the text, the
//! actions under it. Both details draw it; an artist's image comes later.

use std::path::PathBuf;

use gpui::prelude::*;
use gpui::{ClickEvent, Context, Div, ObjectFit, Stateful, div, px};
use tape_app::{CollectionFiles, Page};

use crate::components::selectable_text::selectable_text;
use crate::components::track_list::artwork;
use crate::components::ui::{Key, StripForm, h_flex, key_strip};
use crate::icons::Icon;
use crate::root::{Collections, TapeRoot};

/// The image's size beside the text, in pixels: that of an album's thumbnail.
pub(crate) const IMAGE_SIZE: f32 = 256.;

/// The width the text and play buttons need, in pixels.
const TEXT_MIN_WIDTH: f32 = 172.;

/// The image slot: `path` in the frame of an album's cover, or its fallback
/// (as an album without cover). In `compact` it fills the panel's width when
/// the text wraps under it, and keeps its size beside the text otherwise.
pub(crate) fn header_image(
    id: &'static str,
    path: Option<PathBuf>,
    compact: bool,
) -> Stateful<Div> {
    let image = artwork(path, ObjectFit::Cover, move || {
        div()
            .when(compact, |frame| frame.w_full().aspect_ratio(1.))
            .when(!compact, |frame| frame.size(px(IMAGE_SIZE)).rounded_lg())
            .flex_none()
            .text_xl()
    });
    div()
        .id(id)
        .when(compact, |slot| {
            slot.flex_grow(1.).flex_basis(px(IMAGE_SIZE)).max_w_full()
        })
        .when(!compact, |slot| slot.flex_none())
        .child(image)
}

/// The image beside `text`, which wraps under it when the panel is narrow.
pub(crate) fn detail_header(compact: bool, image: Stateful<Div>, text: Div) -> Div {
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
        .when(!compact, |header| header.px(px(12.)).gap_4())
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

impl TapeRoot {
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
        let play_page = page.clone();
        let more = key_strip(
            StripForm::Bordered,
            [Key::new(
                (id_prefix, 12usize),
                Some(Box::new(cx.listener(
                    move |this, event: &ClickEvent, window, cx| {
                        this.open_collections_menu(
                            Collections::of(&page),
                            &title,
                            files,
                            event.position(),
                            window,
                            cx,
                        );
                    },
                ))),
            )
            .icon(Icon::Ellipsis)
            .tooltip("More")],
        );
        h_flex()
            .flex_wrap()
            .gap_2()
            .child(self.render_play_buttons(id_prefix, files.local > 0, Some(&play_page), cx))
            .child(more)
            .into_any_element()
    }
}
