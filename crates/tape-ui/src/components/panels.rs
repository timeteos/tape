use gpui::prelude::*;
use gpui::{Context, div};

use crate::root::TapeRoot;
use crate::theme::theme;

impl TapeRoot {
    pub(crate) fn render_filter_panel(&self) -> gpui::AnyElement {
        let t = theme();
        div()
            .w(t.panel_width)
            .h_full()
            .flex_none()
            .flex_shrink_0()
            .px_3()
            .py_3()
            .bg(t.bg_panel)
            .border_r_1()
            .border_color(t.border)
            .flex()
            .flex_col()
            .gap_2()
            .child(div().font_weight(gpui::FontWeight::SEMIBOLD).child("Tags"))
            .child(
                div()
                    .text_color(t.text_muted)
                    .child("Tag filters will appear here."),
            )
            .into_any_element()
    }

    pub(crate) fn render_tracklist_panel(&self, cx: &mut Context<Self>) -> gpui::AnyElement {
        let t = theme();
        let entries = self.view_model.tracklist.clone();

        div()
            .w(t.panel_width)
            .h_full()
            .flex_none()
            .flex_shrink_0()
            .px_3()
            .py_3()
            .bg(t.bg_panel)
            .border_l_1()
            .border_color(t.border)
            .flex()
            .flex_col()
            .gap_2()
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .child("Tracklist"),
                    )
                    .child(Self::header_button(
                        "clear-tracklist",
                        "Clear",
                        false,
                        cx.listener(|this, _, _, cx| {
                            this.clear_tracklist();
                            cx.notify();
                        }),
                    )),
            )
            .when(entries.is_empty(), |this| {
                let t = theme();
                this.child(
                    div()
                        .text_color(t.text_muted)
                        .child("The tracklist is empty for now."),
                )
            })
            .when(!entries.is_empty(), |this| {
                this.child(
                    div().flex_1().overflow_hidden().flex().flex_col().child(
                        div()
                            .id("tracklist-scroll")
                            .flex_1()
                            .overflow_y_scroll()
                            .child(div().flex().flex_col().gap_1().children(
                                entries.into_iter().enumerate().map(|(index, entry)| {
                                    let t = theme();
                                    let track_id = entry.id.clone();
                                    div()
                                        .id(("tracklist-entry", index))
                                        .px_2()
                                        .py_2()
                                        .rounded_md()
                                        .bg(if entry.is_current {
                                            t.track_bg_current
                                        } else {
                                            t.bg_panel
                                        })
                                        .hover(|style| style.bg(theme().track_bg_hover))
                                        .cursor_pointer()
                                        .child(
                                            div()
                                                .truncate()
                                                .font_weight(if entry.is_current {
                                                    gpui::FontWeight::SEMIBOLD
                                                } else {
                                                    gpui::FontWeight::NORMAL
                                                })
                                                .child(entry.title),
                                        )
                                        .child(
                                            div()
                                                .text_sm()
                                                .text_color(t.text_muted)
                                                .truncate()
                                                .child(entry.artist),
                                        )
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            this.activate_track_from_view(track_id.clone());
                                            cx.notify();
                                        }))
                                }),
                            )),
                    ),
                )
            })
            .into_any_element()
    }
}
