use std::collections::HashSet;

use gpui::prelude::*;
use gpui::{Context, div};
use tape_app::AppCommand;

use crate::root::TapeRoot;
use crate::theme::theme;

impl TapeRoot {
    pub(crate) fn render_filter_panel(&self, cx: &mut Context<Self>) -> gpui::AnyElement {
        let t = theme();
        let tags = self.tags_view.tags.clone();
        let selected: HashSet<_> = self.tags_view.selected_tags.iter().cloned().collect();
        let has_active_filter = !selected.is_empty();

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
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(div().font_weight(gpui::FontWeight::SEMIBOLD).child("Tags"))
                    .when(has_active_filter, |this| {
                        this.child(Self::header_button(
                            "tag-reset",
                            "Reset",
                            false,
                            cx.listener(|this, _, _, cx| {
                                this.set_tag_filter(None);
                                cx.notify();
                            }),
                        ))
                    }),
            )
            .child(
                div()
                    .id("tag-panel-scroll")
                    .flex_1()
                    .overflow_y_scroll()
                    .child(div().flex().flex_col().gap_1().children(
                        tags.into_iter().enumerate().map(|(index, tag)| {
                            let tag_id = tag.id.clone();
                            let is_selected = selected.contains(&tag.id);
                            div()
                                .id(("tag-panel-row", index))
                                .px_2()
                                .py_2()
                                .rounded_md()
                                .bg(if is_selected { t.bg_active } else { t.bg_panel })
                                .cursor_pointer()
                                .hover(|style| style.bg(theme().bg_muted))
                                .text_color(if is_selected {
                                    t.text_primary
                                } else {
                                    t.text_muted
                                })
                                .child(div().truncate().child(tag.name))
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    let mut next: HashSet<_> =
                                        this.tags_view.selected_tags.iter().cloned().collect();
                                    if !next.remove(&tag_id) {
                                        next.insert(tag_id.clone());
                                    }
                                    this.set_tag_filter((!next.is_empty()).then_some(next));
                                    cx.notify();
                                }))
                        }),
                    )),
            )
            .child(Self::header_button(
                "new-tag-panel-button",
                "New tag",
                false,
                cx.listener(|this, _, _, cx| {
                    this.open_new_tag_modal(None);
                    cx.notify();
                }),
            ))
            .into_any_element()
    }

    pub(crate) fn render_tracklist_panel(&self, cx: &mut Context<Self>) -> gpui::AnyElement {
        let t = theme();
        let entries = self.tracklist_view.rows.clone();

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
                this.child(
                    div()
                        .text_color(t.text_muted)
                        .child("The tracklist is empty for now."),
                )
            })
            .when(!entries.is_empty(), |this| {
                this.child(
                    div()
                        .id("tracklist-scroll")
                        .flex_1()
                        .overflow_y_scroll()
                        .child(div().flex().flex_col().gap_1().children(
                            entries.into_iter().enumerate().map(|(index, entry)| {
                                let track_id = entry.id.clone();
                                div()
                                    .id(("tracklist-entry", index))
                                    .px_2()
                                    .py_2()
                                    .rounded_md()
                                    .bg(t.bg_panel)
                                    .hover(|style| style.bg(theme().track_bg_hover))
                                    .cursor_pointer()
                                    .child(
                                        div()
                                            .truncate()
                                            .font_weight(gpui::FontWeight::SEMIBOLD)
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
                                        this.dispatch(AppCommand::PlayTrack(track_id.clone()));
                                        cx.notify();
                                    }))
                            }),
                        )),
                )
            })
            .into_any_element()
    }
}
