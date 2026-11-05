use std::collections::HashSet;

use gpui::prelude::*;
use gpui::{Context, div, px};
use tape_app::{AppCommand, CatalogGroupSort, DEFAULT_ALBUM_SORT, DEFAULT_TRACK_SORT};
use tape_core::TagId;

use crate::components::content::{group_label, same_group};
use crate::icons::Icon;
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

        let library_collapsed = self.is_library_section_collapsed;
        let tags_collapsed = self.is_tags_section_collapsed;
        let current_group = self.library_group_by();

        let library_rows = [
            (CatalogGroupSort::Track(DEFAULT_TRACK_SORT), Icon::AudioOn),
            (CatalogGroupSort::Album(DEFAULT_ALBUM_SORT), Icon::BookCopy),
            (CatalogGroupSort::Artist, Icon::Person),
        ];

        let search_active = !self.search_view.query.is_empty();
        let search_header = Self::sidebar_section_header(
            "search-section-header",
            "Search",
            Icon::MagnifyingGlass,
            Some(
                div()
                    .flex_none()
                    .text_size(px(12.))
                    .font_weight(gpui::FontWeight::NORMAL)
                    .text_color(t.text_muted)
                    .child("Ctrl-P")
                    .into_any_element(),
            ),
            cx.listener(|this, _, _, cx| {
                this.open_search_modal();
                cx.notify();
            }),
        );
        // The active query, as a selected row under the "Search" title.
        let search_query_row = search_active.then(|| {
            div().px_1().child(
                Self::sidebar_row(
                    "search-query-row",
                    true,
                    Self::icon_image_colored(Icon::MagnifyingGlass, 14., t.icon),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .child(format!("\"{}\"", self.search_view.query)),
                )
                .child(Self::ghost_icon_button(
                    "clear-search",
                    Icon::Close,
                    cx.listener(|this, _, _, cx| {
                        this.search_query.clear();
                        this.search_draft.clear();
                        this.dispatch(AppCommand::SetSearchQuery(String::new()));
                        cx.notify();
                    }),
                ))
                .on_click(cx.listener(|this, _, _, cx| {
                    this.open_search_modal();
                    cx.notify();
                })),
            )
        });

        div()
            .w(t.sidebar_width)
            .h_full()
            .flex_none()
            .flex_shrink_0()
            .bg(t.bg_panel)
            .border_r_1()
            .border_color(t.border)
            .flex()
            .flex_col()
            .child(search_header)
            .children(search_query_row)
            .child(Self::sidebar_divider())
            .child(Self::sidebar_section_header(
                "library-section-header",
                "Library",
                Self::disclosure_icon(library_collapsed),
                None,
                cx.listener(|this, _, _, cx| {
                    this.is_library_section_collapsed = !this.is_library_section_collapsed;
                    cx.notify();
                }),
            ))
            .when(!library_collapsed, |this| {
                this.child(
                    div().flex().flex_col().px_1().children(
                        library_rows
                            .into_iter()
                            .enumerate()
                            .map(|(index, (group_by, icon))| {
                                let is_selected = same_group(current_group, group_by);
                                Self::sidebar_row(
                                    ("library-row", index),
                                    is_selected,
                                    Self::icon_image_colored(
                                        icon,
                                        14.,
                                        if is_selected { t.icon } else { t.icon_muted },
                                    ),
                                )
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .truncate()
                                        .child(group_label(group_by)),
                                )
                                .on_click(cx.listener(
                                    move |this, _, _, cx| {
                                        this.set_catalog_query(group_by, 0..200);
                                        cx.notify();
                                    },
                                ))
                            }),
                    ),
                )
            })
            .child(Self::sidebar_divider())
            .child(
                div()
                    .when(!tags_collapsed, |this| this.flex_1().min_h_0())
                    .flex()
                    .flex_col()
                    .child(Self::sidebar_section_header(
                        "tags-section-header",
                        "Tags",
                        Self::disclosure_icon(tags_collapsed),
                        Some(
                            div()
                                .flex()
                                .items_center()
                                .gap_1()
                                .when(has_active_filter, |this| {
                                    this.child(Self::ghost_text_button(
                                        "tag-reset",
                                        "Reset",
                                        cx.listener(|this, _, _, cx| {
                                            this.set_tag_filter(None);
                                            cx.notify();
                                        }),
                                    ))
                                })
                                .child(Self::ghost_icon_button(
                                    "new-tag-panel-button",
                                    Icon::Plus,
                                    cx.listener(|this, _, _, cx| {
                                        this.open_new_tag_modal(None);
                                        cx.notify();
                                    }),
                                ))
                                .into_any_element(),
                        ),
                        cx.listener(|this, _, _, cx| {
                            this.is_tags_section_collapsed = !this.is_tags_section_collapsed;
                            cx.notify();
                        }),
                    ))
                    .when(!tags_collapsed, |this| {
                        this.child(
                            div()
                                .id("tag-panel-scroll")
                                .flex_1()
                                .min_h_0()
                                .px_1()
                                .overflow_y_scroll()
                                .child(div().flex().flex_col().children(
                                    tags.into_iter().enumerate().map(|(index, tag)| {
                                        let tag_id = tag.id.clone();
                                        let point_tag_id = tag.id.clone();
                                        let is_selected = selected.contains(&tag.id);
                                        Self::sidebar_row(
                                            ("tag-panel-row", index),
                                            is_selected,
                                            Self::icon_image_colored(Icon::Hash, 14., t.icon_muted),
                                        )
                                        // The whole row filters by the tag; only the
                                        // trailing dot has the "add to selection" click.
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            if let Some(next) = next_tag_filter(
                                                TagClickField::Text,
                                                tag_id.clone(),
                                                this.tags_view.selected_tags.as_deref(),
                                            ) {
                                                this.set_tag_filter(next);
                                            }
                                            cx.notify();
                                        }))
                                        .child(div().flex_1().min_w_0().truncate().child(tag.name))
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
                                                        .when(!show_points, |this| {
                                                            this.invisible()
                                                        }),
                                                )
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
                                    }),
                                )),
                        )
                    }),
            )
            .into_any_element()
    }

    /// Zed `ListHeader`-style collapsible section header.
    /// Section title of the sidebar (Search, Library, Tags): brighter and
    /// bolder than the rows below it, with a leading icon and an optional
    /// end slot. Clicking the title runs `on_click`.
    fn sidebar_section_header(
        id: &'static str,
        label: &'static str,
        leading_icon: Icon,
        end_slot: Option<gpui::AnyElement>,
        on_click: impl Fn(&gpui::ClickEvent, &mut gpui::Window, &mut gpui::App) + 'static,
    ) -> gpui::AnyElement {
        let t = theme();
        div()
            .id(id)
            .w_full()
            .h(px(32.))
            .flex_none()
            .px(px(10.))
            .flex()
            .items_center()
            .justify_between()
            .cursor_pointer()
            .text_size(px(13.))
            .font_weight(gpui::FontWeight::SEMIBOLD)
            .text_color(t.text_primary)
            .hover(|style| style.bg(theme().ghost_hover))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .child(Self::icon_image_colored(leading_icon, 14., t.icon))
                    .child(label),
            )
            .children(end_slot)
            .on_click(on_click)
            .into_any_element()
    }

    fn disclosure_icon(collapsed: bool) -> Icon {
        if collapsed {
            Icon::ChevronRight
        } else {
            Icon::ChevronDown
        }
    }

    /// A very light horizontal rule between sidebar sections.
    fn sidebar_divider() -> gpui::AnyElement {
        div()
            .flex_none()
            .mx_2()
            .my_1()
            .h(px(1.))
            .bg(theme().divider)
            .into_any_element()
    }

    /// Zed `ListItem`-style sidebar row: 24px tall, 14px icon, single-line label.
    fn sidebar_row(
        id: impl Into<gpui::ElementId>,
        selected: bool,
        icon: gpui::AnyElement,
    ) -> gpui::Stateful<gpui::Div> {
        let t = theme();
        div()
            .id(id)
            .w_full()
            .h(px(24.))
            .px(px(6.))
            .gap(px(6.))
            .flex()
            .flex_none()
            .items_center()
            .rounded_sm()
            .cursor_pointer()
            .text_sm()
            .text_color(if selected {
                t.text_primary
            } else {
                t.text_muted
            })
            .when(selected, |this| this.bg(t.ghost_selected))
            .when(!selected, |this| {
                this.hover(|style| style.bg(theme().ghost_hover))
            })
            .child(icon)
    }

    pub(crate) fn render_tracklist_panel(&self, cx: &mut Context<Self>) -> gpui::AnyElement {
        let t = theme();
        let entries = self.tracklist_view.rows.clone();

        div()
            .w(t.panel_width)
            .h_full()
            .flex_none()
            .flex_shrink_0()
            .p_3()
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
                                        this.dispatch(AppCommand::ActivateTracklistEntry(index));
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
