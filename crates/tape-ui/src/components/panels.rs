use gpui::prelude::*;
use gpui::{Context, div};
use tape_app::TracklistEntryKind;

use crate::root::TapeRoot;
use crate::theme::theme;

impl TapeRoot {
    pub(crate) fn render_filter_panel(&self, cx: &mut Context<Self>) -> gpui::AnyElement {
        let t = theme();
        let tags = self.tags_view.tags.clone();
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
                    .child(div().font_weight(gpui::FontWeight::SEMIBOLD).child("Tags")),
            )
            .child(
                div()
                    .id("tag-panel-scroll")
                    .flex_1()
                    .overflow_y_scroll()
                    .child(div().flex().flex_col().gap_1().children(
                        tags.into_iter().enumerate().map(|(index, tag)| {
                            div()
                                .id(("tag-panel-row", index))
                                .px_2()
                                .py_2()
                                .rounded_md()
                                .bg(t.bg_panel)
                                .hover(|style| style.bg(theme().bg_muted))
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .justify_between()
                                        .gap_2()
                                        .child(div().truncate().child(tag.name))
                                        .child(
                                            div()
                                                .text_xs()
                                                .text_color(t.text_muted)
                                                .child(tag.track_count.to_string()),
                                        ),
                                )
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
                                    let position = entry.position;
                                    let is_current = entry.is_current();
                                    let row_bg = if is_current {
                                        t.track_bg_current
                                    } else if entry.kind == TracklistEntryKind::Manual {
                                        t.bg_active
                                    } else {
                                        t.bg_panel
                                    };
                                    let badge = match entry.kind {
                                        TracklistEntryKind::Current => None,
                                        TracklistEntryKind::History => {
                                            Some(("Played", t.bg_muted, t.text_faint))
                                        }
                                        TracklistEntryKind::Manual => {
                                            Some(("Added", t.bg_muted, t.accent))
                                        }
                                        TracklistEntryKind::Generated => {
                                            Some(("Generated", t.bg_muted, t.text_muted))
                                        }
                                    };
                                    div()
                                        .id(("tracklist-entry", index))
                                        .px_2()
                                        .py_2()
                                        .rounded_md()
                                        .bg(row_bg)
                                        .hover(|style| style.bg(theme().track_bg_hover))
                                        .when(position.is_some(), |this| this.cursor_pointer())
                                        .child(
                                            div()
                                                .flex()
                                                .items_start()
                                                .justify_between()
                                                .gap_2()
                                                .child(
                                                    div()
                                                        .flex_1()
                                                        .truncate()
                                                        .font_weight(if is_current {
                                                            gpui::FontWeight::SEMIBOLD
                                                        } else {
                                                            gpui::FontWeight::NORMAL
                                                        })
                                                        .child(entry.title),
                                                )
                                                .when_some(
                                                    badge,
                                                    |this, (label, bg, text_color)| {
                                                        this.child(
                                                            div()
                                                                .flex_none()
                                                                .px_2()
                                                                .py_1()
                                                                .rounded_md()
                                                                .bg(bg)
                                                                .text_xs()
                                                                .text_color(text_color)
                                                                .child(label),
                                                        )
                                                    },
                                                ),
                                        )
                                        .child(
                                            div()
                                                .text_sm()
                                                .text_color(
                                                    if entry.kind == TracklistEntryKind::History {
                                                        t.text_faint
                                                    } else {
                                                        t.text_muted
                                                    },
                                                )
                                                .truncate()
                                                .child(entry.artist),
                                        )
                                        .when_some(position, |this, position| {
                                            this.on_click(cx.listener(move |this, _, _, cx| {
                                                if let Err(error) = this
                                                    .app_shell
                                                    .activate_tracklist_entry(position)
                                                {
                                                    this.local_error = Some(error.message);
                                                }
                                                cx.notify();
                                            }))
                                        })
                                }),
                            )),
                    ),
                )
            })
            .into_any_element()
    }
}
