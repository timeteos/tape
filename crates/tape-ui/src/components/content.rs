use gpui::prelude::*;
use gpui::{Context, div, px, relative};
use tape_app::{LibraryGroupBy, TrackSortAttribute};

use crate::icons::Icon;
use crate::root::TapeRoot;
use crate::theme::theme;

impl TapeRoot {
    pub(crate) fn render_content_header(&self, cx: &mut Context<Self>) -> gpui::AnyElement {
        div()
            .w_full()
            .h(px(36.))
            .flex()
            .items_center()
            .justify_between()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_3()
                    .child(Self::icon_button(
                        "toggle-tags",
                        Icon::PanelTags,
                        self.is_filter_panel_open,
                        cx.listener(|this, _, _, cx| {
                            this.is_filter_panel_open = !this.is_filter_panel_open;
                            cx.notify();
                        }),
                    ))
                    .children(
                        // TODO(ui-maint): `group_by` is still mostly presentational. Once album
                        // and artist views exist, route this through typed view models instead of
                        // keeping display-specific branching in the root view.
                        [
                            LibraryGroupBy::Track,
                            LibraryGroupBy::Album,
                            LibraryGroupBy::Artist,
                        ]
                        .into_iter()
                        .enumerate()
                        .map(|(index, group_by)| {
                            let t = theme();
                            let is_selected = self.view_model.group_by() == group_by;
                            div()
                                .id(("group-by", index))
                                .cursor_pointer()
                                .text_color(if is_selected {
                                    t.text_primary
                                } else {
                                    t.text_muted
                                })
                                .font_weight(if is_selected {
                                    gpui::FontWeight::SEMIBOLD
                                } else {
                                    gpui::FontWeight::NORMAL
                                })
                                .child(group_by.label())
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    if let Err(error) = this.app_shell.set_group_by(group_by) {
                                        this.local_error = Some(error.message);
                                    }
                                    cx.notify();
                                }))
                        }),
                    ),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .when(!self.view_model.search_query().is_empty(), |this| {
                        let t = theme();
                        this.child(
                            div()
                                .px_2()
                                .py_1()
                                .bg(t.bg_muted)
                                .rounded_md()
                                .text_sm()
                                .child(format!("\"{}\"", self.view_model.search_query())),
                        )
                    })
                    .when(!self.view_model.search_query().is_empty(), |this| {
                        this.child(Self::header_button(
                            "clear-search",
                            "Clear",
                            false,
                            cx.listener(|this, _, _, cx| {
                                this.search_query.clear();
                                this.search_draft.clear();
                                if let Err(error) = this.app_shell.clear_search() {
                                    this.local_error = Some(error.message);
                                }
                                cx.notify();
                            }),
                        ))
                    })
                    .child(Self::icon_button(
                        "open-search",
                        Icon::PanelSearch,
                        self.is_search_modal_open,
                        cx.listener(|this, _, _, cx| {
                            this.open_search_modal();
                            cx.notify();
                        }),
                    )),
            )
            .into_any_element()
    }

    pub(crate) fn render_sort_header(&self, cx: &mut Context<Self>) -> gpui::AnyElement {
        let t = theme();
        div()
            .w_full()
            .h(px(28.))
            .flex()
            .items_center()
            .text_sm()
            .text_color(t.text_secondary)
            .children(
                [
                    (TrackSortAttribute::Title, 0.38_f32),
                    (TrackSortAttribute::Album, 0.28_f32),
                    (TrackSortAttribute::Artist, 0.24_f32),
                ]
                .into_iter()
                .enumerate()
                .map(|(index, (attribute, basis))| {
                    let suffix = if self.view_model.sort_attribute() == attribute {
                        if self.view_model.sort_ascending() {
                            " ↑"
                        } else {
                            " ↓"
                        }
                    } else {
                        ""
                    };

                    div()
                        .id(("sort", index))
                        .flex_grow()
                        .flex_basis(relative(basis))
                        .truncate()
                        .text_left()
                        .cursor_pointer()
                        .child(format!("{}{}", attribute.label(), suffix))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.update_sort(attribute);
                            cx.notify();
                        }))
                }),
            )
            .child(
                div()
                    .id(("sort", 999usize))
                    .w(t.duration_column_width)
                    .flex_none()
                    .truncate()
                    .text_left()
                    .cursor_pointer()
                    .child(format!(
                        "Duration{}",
                        if self.view_model.sort_attribute() == TrackSortAttribute::Duration {
                            if self.view_model.sort_ascending() {
                                " ↑"
                            } else {
                                " ↓"
                            }
                        } else {
                            ""
                        }
                    ))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.update_sort(TrackSortAttribute::Duration);
                        cx.notify();
                    })),
            )
            .into_any_element()
    }
}
