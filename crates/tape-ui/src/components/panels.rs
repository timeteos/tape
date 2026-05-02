use gpui::prelude::*;
use gpui::{Context, div};
use tape_app::TracklistEntryKind;

use crate::root::TapeRoot;
use crate::theme::theme;

impl TapeRoot {
    pub(crate) fn render_filter_panel(&self, cx: &mut Context<Self>) -> gpui::AnyElement {
        let t = theme();
        let tags = self.tags_view.tags.clone();
        let has_active_filter = self.tags_view.has_active_filter;
        let selected_count = if has_active_filter {
            tags.iter().filter(|t| t.selected).count()
        } else {
            0
        };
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
                        this.child(
                            div()
                                .flex()
                                .items_center()
                                .gap_2()
                                .child(Self::header_button(
                                    "tag-select-all",
                                    "Select all",
                                    false,
                                    cx.listener(|this, _, _, cx| {
                                        let all: std::collections::HashSet<_> = this
                                            .tags_view
                                            .tags
                                            .iter()
                                            .map(|t| t.id.clone())
                                            .collect();
                                        eprintln!(
                                            "[tape-ui] tag select all sending selected_tags={:?}",
                                            all.iter().map(|t| t.0.clone()).collect::<Vec<_>>(),
                                        );
                                        if let Err(error) =
                                            this.app_shell.set_selected_tags(Some(all))
                                        {
                                            this.local_error = Some(error.message);
                                        }
                                        cx.notify();
                                    }),
                                ))
                                .child(Self::header_button(
                                    "tag-reset",
                                    "Reset",
                                    false,
                                    cx.listener(|this, _, _, cx| {
                                        eprintln!("[tape-ui] tag reset sending selected_tags=[]");
                                        if let Err(error) = this
                                            .app_shell
                                            .set_selected_tags(None)
                                        {
                                            this.local_error = Some(error.message);
                                        }
                                        cx.notify();
                                    }),
                                )),
                        )
                    }),
            )
            .child(
                div()
                    .id("tag-panel-scroll")
                    .flex_1()
                    .overflow_y_scroll()
                    .child(div().flex().flex_col().gap_1().children(
                        tags.into_iter().enumerate().map(|(index, tag)| {
                            let tag_id_for_dot = tag.id.clone();
                            let tag_id_for_text = tag.id.clone();
                            let is_selected = tag.selected;
                            let row_bg = if is_selected && has_active_filter {
                                t.bg_active
                            } else {
                                t.bg_panel
                            };
                            let text_color = if !has_active_filter || is_selected {
                                t.text_primary
                            } else {
                                t.text_muted
                            };
                            div()
                                .id(("tag-panel-row", index))
                                .px_2()
                                .py_2()
                                .rounded_md()
                                .bg(row_bg)
                                .cursor_pointer()
                                .hover(|style| style.bg(theme().bg_muted))
                                .flex()
                                .items_center()
                                .gap_2()
                                .when(has_active_filter, |this| {
                                    let dot_color = if is_selected {
                                        gpui::rgb(0x4ade80) // green
                                    } else {
                                        gpui::rgb(0xf87171) // red
                                    };
                                    this.child(
                                        div()
                                            .id(("tag-dot", index))
                                            .w(gpui::px(14.))
                                            .h(gpui::px(14.))
                                            .flex_none()
                                            .rounded(gpui::px(7.))
                                            .bg(dot_color)
                                            .when(!is_selected, |d| {
                                                d.border_1()
                                                    .border_color(gpui::rgba(0x00000040))
                                            })
                                            .cursor_pointer()
                                            .on_click(cx.listener(
                                                move |this, _, _, cx| {
                                                    cx.stop_propagation();
                                                    let new_selection = if is_selected {
                                                        // Dot click on selected tag: deselect it
                                                        let selected: std::collections::HashSet<_> =
                                                            this.tags_view
                                                                .tags
                                                                .iter()
                                                                .filter(|t| {
                                                                    t.selected
                                                                        && t.id != tag_id_for_dot
                                                                })
                                                                .map(|t| t.id.clone())
                                                                .collect();
                                                        Some(selected)
                                                    } else {
                                                        // Dot click on unselected tag: select it
                                                        let mut selected:
                                                            std::collections::HashSet<_> =
                                                            this.tags_view
                                                                .tags
                                                                .iter()
                                                                .filter(|t| t.selected)
                                                                .map(|t| t.id.clone())
                                                                .collect();
                                                        selected
                                                            .insert(tag_id_for_dot.clone());
                                                        Some(selected)
                                                    };
                                                    eprintln!(
                                                        "[tape-ui] tag dot click tag_id={} is_selected={} sending selected_tags={:?}",
                                                        tag_id_for_dot.0,
                                                        is_selected,
                                                        new_selection.as_ref().map(|s| s.iter().map(|t| t.0.clone()).collect::<Vec<_>>()),
                                                    );
                                                    if let Err(error) = this
                                                        .app_shell
                                                        .set_selected_tags(new_selection)
                                                    {
                                                        this.local_error = Some(error.message);
                                                    }
                                                    cx.notify();
                                                },
                                            )),
                                    )
                                })
                                .child(
                                    div()
                                        .flex_1()
                                        .flex()
                                        .items_center()
                                        .justify_between()
                                        .gap_2()
                                        .child(
                                            div().truncate().text_color(text_color).child(tag.name),
                                        )
                                        .child(
                                            div()
                                                .text_xs()
                                                .text_color(t.text_muted)
                                                .child(tag.track_count.to_string()),
                                        ),
                                )
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    let multiselect = selected_count > 1;
                                    let new_selection = if !has_active_filter {
                                        // No filter: select just this tag
                                        Some(std::collections::HashSet::from([tag_id_for_text.clone()]))
                                    } else if !multiselect && is_selected {
                                        // Single selected, clicking it: reset
                                        None
                                    } else if !multiselect && !is_selected {
                                        // Single selected, clicking another: select only it
                                        Some(std::collections::HashSet::from([tag_id_for_text.clone()]))
                                    } else if is_selected {
                                        // Multiselect, clicking selected tag: remove it
                                        let selected: std::collections::HashSet<_> = this
                                            .tags_view
                                            .tags
                                            .iter()
                                            .filter(|t| t.selected && t.id != tag_id_for_text)
                                            .map(|t| t.id.clone())
                                            .collect();
                                        Some(selected)
                                    } else {
                                        // Multiselect, clicking unselected tag: add it
                                        let mut selected: std::collections::HashSet<_> = this
                                            .tags_view
                                            .tags
                                            .iter()
                                            .filter(|t| t.selected)
                                            .map(|t| t.id.clone())
                                            .collect();
                                        selected.insert(tag_id_for_text.clone());
                                        Some(selected)
                                    };
                                    eprintln!(
                                        "[tape-ui] tag text click tag_id={} is_selected={} has_active_filter={} selected_count={} sending selected_tags={:?}",
                                        tag_id_for_text.0,
                                        is_selected,
                                        has_active_filter,
                                        selected_count,
                                        new_selection.as_ref().map(|s| s.iter().map(|t| t.0.clone()).collect::<Vec<_>>()),
                                    );
                                    if let Err(error) =
                                        this.app_shell.set_selected_tags(new_selection)
                                    {
                                        this.local_error = Some(error.message);
                                    }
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
