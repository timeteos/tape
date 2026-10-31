use std::collections::HashSet;

use gpui::prelude::*;
use gpui::{Context, div, px};
use tape_app::AppCommand;
use tape_core::TagId;

use crate::root::TapeRoot;
use crate::theme::theme;

impl TapeRoot {
    pub(crate) fn render_filter_panel(&self, cx: &mut Context<Self>) -> gpui::AnyElement {
        let t = theme();
        let tags = self.tags_view.tags.clone();
        let selected: HashSet<_> = self
            .tags_view
            .selected_tags
            .clone()
            .unwrap_or_default()
            .into_iter()
            .collect();
        let has_active_filter = self.tags_view.selected_tags.is_some();
        let show_points = !selected.is_empty();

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
                            let point_tag_id = tag.id.clone();
                            let is_selected = selected.contains(&tag.id);
                            div()
                                .id(("tag-panel-row", index))
                                .px_2()
                                .py_2()
                                .rounded_md()
                                .bg(if is_selected { t.bg_active } else { t.bg_panel })
                                .hover(|style| style.bg(theme().bg_muted))
                                .text_color(if is_selected {
                                    t.text_primary
                                } else {
                                    t.text_muted
                                })
                                .flex()
                                .items_center()
                                .gap_2()
                                .child(
                                    div()
                                        .id(("tag-panel-point", index))
                                        .w(px(14.))
                                        .h(px(14.))
                                        .flex_none()
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .child(
                                            div()
                                                .w(px(7.))
                                                .h(px(7.))
                                                .rounded_full()
                                                .bg(if is_selected {
                                                    t.accent
                                                } else {
                                                    t.text_faint
                                                })
                                                .when(!show_points, |this| this.invisible()),
                                        )
                                        .cursor_pointer()
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            cx.stop_propagation();
                                            if let Some(next) = next_tag_filter(
                                                TagClickField::PointIndicator,
                                                point_tag_id.clone(),
                                                this.tags_view.selected_tags.as_deref(),
                                            ) {
                                                this.set_tag_filter(next);
                                            }
                                            cx.notify();
                                        })),
                                )
                                .child(
                                    div()
                                        .id(("tag-panel-text", index))
                                        .flex_grow(1.)
                                        .truncate()
                                        .cursor_pointer()
                                        .child(tag.name)
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            cx.stop_propagation();
                                            if let Some(next) = next_tag_filter(
                                                TagClickField::Text,
                                                tag_id.clone(),
                                                this.tags_view.selected_tags.as_deref(),
                                            ) {
                                                this.set_tag_filter(next);
                                            }
                                            cx.notify();
                                        })),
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
                                let tag_menu_track_id = entry.id.clone();
                                let tag_menu_track_title = entry.title.clone();
                                let tag_menu_tag_ids = entry.tag_ids.clone();
                                let tag_button_active = !entry.tag_ids.is_empty()
                                    || self
                                        .track_tag_menu
                                        .as_ref()
                                        .is_some_and(|menu| menu.track_id == entry.id);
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
                                            .flex()
                                            .items_center()
                                            .gap_2()
                                            .child(
                                                div()
                                                    .flex_grow(1.)
                                                    .truncate()
                                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                                    .child(entry.title),
                                            )
                                            .child(Self::track_tag_button(
                                                ("tracklist-entry-tags", index),
                                                tag_button_active,
                                                cx.listener(
                                                    move |this, event: &gpui::ClickEvent, _, cx| {
                                                        cx.stop_propagation();
                                                        this.open_track_tag_menu(
                                                            tag_menu_track_id.clone(),
                                                            tag_menu_track_title.clone(),
                                                            tag_menu_tag_ids.clone(),
                                                            event.position(),
                                                        );
                                                        cx.notify();
                                                    },
                                                ),
                                            )),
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

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum TagClickField {
    Text,
    PointIndicator,
}

fn next_tag_filter(
    field: TagClickField,
    clicked_tag_id: TagId,
    selected_tags: Option<&[TagId]>,
) -> Option<Option<HashSet<TagId>>> {
    let mut next = selected_tags.unwrap_or_default().to_vec();
    let is_selected = next.contains(&clicked_tag_id);
    let len = next.len();

    match (field, is_selected, len) {
        (TagClickField::Text, false, 0 | 1) => Some(Some(HashSet::from([clicked_tag_id]))),
        (TagClickField::Text, false, _) => {
            next.push(clicked_tag_id);
            Some(Some(next.into_iter().collect()))
        }
        (TagClickField::Text, true, 1) => Some(None),
        (TagClickField::Text, true, _) => {
            next.retain(|tag_id| *tag_id != clicked_tag_id);
            Some(Some(next.into_iter().collect()))
        }
        (TagClickField::PointIndicator, _, 0) => None,
        (TagClickField::PointIndicator, true, 1) => Some(Some(HashSet::new())),
        (TagClickField::PointIndicator, true, _) => {
            next.retain(|tag_id| *tag_id != clicked_tag_id);
            Some(Some(next.into_iter().collect()))
        }
        (TagClickField::PointIndicator, false, _) => {
            next.push(clicked_tag_id);
            Some(Some(next.into_iter().collect()))
        }
    }
}
