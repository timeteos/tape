use gpui::prelude::*;
use gpui::{MouseButton, ObjectFit, SharedString, div, img, px};

use crate::components::modal::modal_layer;
use crate::icons::Icon;
use crate::root::TapeRoot;
use crate::search_list::{Row, Section};
use crate::theme::theme;

impl TapeRoot {
    /// The search palette: an input over the artists, albums and tracks the
    /// typed text finds. The keys are handled in `root.rs`.
    pub(crate) fn render_search_modal(&self, cx: &mut gpui::Context<Self>) -> gpui::AnyElement {
        if !self.is_search_modal_open {
            return div().into_any_element();
        }

        let t = theme();
        let rows = self.search_rows();
        let list = div()
            .id("search-palette-list")
            .flex()
            .flex_col()
            .max_h(px(440.))
            .overflow_y_scroll()
            .track_scroll(&self.search_scroll)
            .children(
                rows.iter()
                    .enumerate()
                    .map(|(ix, row)| self.render_search_row(ix, *row, cx)),
            );

        let card = div()
            .w(px(550.))
            .max_h(px(500.))
            .bg(t.bg_surface)
            .border_1()
            .border_color(t.border_modal)
            .rounded_lg()
            .shadow_lg()
            .overflow_hidden()
            .flex()
            .flex_col()
            .child(
                div()
                    .w_full()
                    .min_h(px(44.))
                    .px_3()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(Self::icon_image_colored(
                        Icon::MagnifyingGlass,
                        14.,
                        t.icon_muted,
                    ))
                    .child(if self.search_draft.is_empty() {
                        div()
                            .text_color(t.text_muted)
                            .child("Search artists, albums and tracks")
                    } else {
                        div().child(SharedString::from(format!("{}|", self.search_draft)))
                    }),
            )
            .when(!rows.is_empty(), |card| {
                card.child(div().h(px(1.)).bg(t.divider)).child(list)
            });

        modal_layer(
            "search-modal-backdrop",
            card,
            Some(Box::new(cx.listener(|this, _, _, cx| {
                this.close_search_modal();
                cx.notify();
            }))),
        )
    }

    fn render_search_row(
        &self,
        ix: usize,
        row: Row,
        cx: &mut gpui::Context<Self>,
    ) -> gpui::AnyElement {
        let t = theme();
        let results = &self.search_results;
        let (artwork, name, detail) = match row {
            Row::Header(section) => {
                return div()
                    .px_3()
                    .pt_2()
                    .pb_1()
                    .text_size(px(11.))
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .text_color(t.text_muted)
                    .child(section.title())
                    .into_any_element();
            }
            Row::ShowMore { hidden, .. } => (None, format!("Show {hidden} more..."), String::new()),
            Row::Item { section, index } => match section {
                Section::Artists => {
                    let artist = &results.artists[index];
                    (None, artist.name.clone(), String::new())
                }
                Section::Albums => {
                    let album = &results.albums[index];
                    (
                        album.artwork_path.clone(),
                        album.title.clone(),
                        album.artist.clone(),
                    )
                }
                Section::Tracks => {
                    let track = &results.tracks[index];
                    (
                        track.artwork_path.clone(),
                        track.title.clone(),
                        track.artist.clone(),
                    )
                }
            },
        };
        let is_artist = matches!(
            row,
            Row::Item {
                section: Section::Artists,
                ..
            }
        );
        let is_item = matches!(row, Row::Item { .. });
        let placeholder = || {
            div()
                .size(px(16.))
                .flex_none()
                .rounded_sm()
                .bg(t.artwork_fallback_bg)
                .into_any_element()
        };
        let thumbnail = if !is_item {
            None
        } else if is_artist {
            Some(Self::icon_image_colored(Icon::Person, 16., t.icon_muted))
        } else {
            Some(match artwork {
                Some(path) => div()
                    .size(px(16.))
                    .flex_none()
                    .rounded_sm()
                    .overflow_hidden()
                    .child(
                        img(path)
                            .size_full()
                            .object_fit(ObjectFit::Cover)
                            .with_fallback(placeholder),
                    )
                    .into_any_element(),
                None => placeholder(),
            })
        };

        div()
            .id(("search-row", ix))
            .h(px(32.))
            .px_3()
            .flex()
            .flex_none()
            .items_center()
            .gap_2()
            .cursor_pointer()
            .when(self.search_selected == Some(ix), |d| d.bg(t.track_bg_hover))
            .on_hover(cx.listener(move |this, hovered: &bool, _, cx| {
                if *hovered && this.search_selected != Some(ix) {
                    this.search_selected = Some(ix);
                    cx.notify();
                }
            }))
            .on_click(cx.listener(move |this, _, _, cx| {
                this.activate_search_row(ix);
                cx.notify();
            }))
            .on_mouse_down(
                MouseButton::Middle,
                cx.listener(move |this, _, _, cx| {
                    this.play_search_row_next(ix);
                    cx.notify();
                }),
            )
            .children(thumbnail)
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_color(if is_item {
                        t.text_primary
                    } else {
                        t.text_muted
                    })
                    .child(name),
            )
            .when(!detail.is_empty(), |d| {
                d.child(
                    div()
                        .flex_none()
                        .max_w(px(200.))
                        .truncate()
                        .text_size(px(12.))
                        .text_color(t.text_muted)
                        .child(detail),
                )
            })
            .into_any_element()
    }

    pub(crate) fn render_new_tag_modal(&self, cx: &mut gpui::Context<Self>) -> gpui::AnyElement {
        if self.new_tag_modal.is_none() {
            return div().into_any_element();
        }

        let t = theme();
        let card = div()
            .w(px(420.))
            .px_4()
            .py_4()
            .bg(t.bg_surface)
            .border_1()
            .border_color(t.border_modal)
            .rounded_lg()
            .shadow_lg()
            .flex()
            .flex_col()
            .gap_3()
            .child(
                div()
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .child("New tag"),
            )
            .child(
                div()
                    .w_full()
                    .min_h(px(40.))
                    .px_3()
                    .py_2()
                    .bg(t.bg_input)
                    .border_1()
                    .border_color(t.border_input)
                    .rounded_sm()
                    .child(if self.new_tag_draft.is_empty() {
                        SharedString::from("Tag name")
                    } else {
                        SharedString::from(format!("{}|", self.new_tag_draft))
                    }),
            )
            .child(
                div()
                    .flex()
                    .justify_end()
                    .gap_2()
                    .child(Self::header_button(
                        "cancel-new-tag",
                        "Cancel",
                        false,
                        cx.listener(|this, _, _, cx| {
                            this.close_new_tag_modal();
                            cx.notify();
                        }),
                    ))
                    .child(Self::header_button(
                        "create-new-tag",
                        "Create",
                        false,
                        cx.listener(|this, _, _, cx| {
                            this.apply_new_tag();
                            cx.notify();
                        }),
                    )),
            );

        modal_layer(
            "new-tag-modal-backdrop",
            card,
            Some(Box::new(cx.listener(|this, _, _, cx| {
                this.close_new_tag_modal();
                cx.notify();
            }))),
        )
    }
}
