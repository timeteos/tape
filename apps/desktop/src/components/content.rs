use gpui::prelude::*;
use gpui::{Context, Focusable, Window, div, px, relative};

use tape_app::{
    AppCommand, CatalogViewModel, FALLBACK_TRACK_SORT, SortOrder, TagCommand, TrackSortAttribute,
};

use crate::icons::Icon;
use crate::root::TapeRoot;
use crate::root::tags::{DESCRIPTION_LIMIT, collapsed};
use crate::theme::theme;

impl TapeRoot {
    /// Title header of the library listings: "All music", or the selected
    /// tags, with Play and Shuffle for what is listed. With a selection, its
    /// back arrow clears it, as the tags panel's "Reset" does.
    pub(crate) fn render_content_header(
        &self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<gpui::AnyElement> {
        let totals = match &self.catalog_view {
            CatalogViewModel::Tracks(data) => data.totals,
            CatalogViewModel::Albums(data) => data.totals,
            CatalogViewModel::Artists(data) => data.totals,
            _ => return None,
        };
        let selected = self.tags_view.selected_tags.as_ref();
        let title = match selected {
            None => "All music".to_owned(),
            Some(selected) if selected.is_empty() => "Untagged".to_owned(),
            Some(selected) => self
                .tags_view
                .tags
                .iter()
                .filter(|tag| selected.contains(&tag.id))
                .map(|tag| tag.name.as_str())
                .collect::<Vec<_>>()
                .join(" & "),
        };
        let t = theme();
        let tag = selected
            .filter(|selected| selected.len() == 1)
            .and_then(|selected| self.tags_view.tags.iter().find(|tag| tag.id == selected[0]));
        let buttons = self.render_play_buttons("content-play", totals.downloaded_bytes > 0, cx);
        let row = div()
            .w_full()
            .flex()
            .items_center()
            .gap_2()
            .when(selected.is_some(), |row| {
                row.child(Self::ghost_icon_button(
                    "tag-header-back",
                    Icon::ArrowLeft,
                    cx.listener(|this, _, _, cx| {
                        this.set_tag_filter(None);
                        cx.notify();
                    }),
                ))
            });
        let row = match tag.zip(self.tag_header.as_ref()) {
            Some((tag, header)) => {
                row.child(self.render_tag_header_edit(tag, header, buttons, window, cx))
            }
            None => row
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .text_size(px(20.))
                        .font_weight(gpui::FontWeight::SEMIBOLD)
                        .text_color(t.text_primary)
                        .child(title),
                )
                .child(buttons),
        };
        Some(
            div()
                .w_full()
                .flex_none()
                .px_4()
                .pt_4()
                .pb_2()
                .flex()
                .flex_col()
                .child(row)
                .into_any_element(),
        )
    }

    /// The image, name and description of the one selected tag, edited in place.
    fn render_tag_header_edit(
        &self,
        tag: &tape_app::TagViewModel,
        header: &crate::root::tags::TagHeader,
        play_buttons: gpui::AnyElement,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        let t = theme();
        let tag_id = tag.id.clone();
        let remove_id = tag.id.clone();
        let count = collapsed(header.description.read(cx).text())
            .chars()
            .count();
        let description_focused = header
            .description
            .read(cx)
            .focus_handle(cx)
            .is_focused(window);
        let choose = cx.listener(move |this, _: &gpui::ClickEvent, _, cx| {
            // For the tag it was opened for, whatever is selected when a file
            // is chosen.
            let tag_id = tag_id.clone();
            this.choose_image(cx, move |this, path, _| {
                this.dispatch(AppCommand::Tags(TagCommand::SetImage {
                    tag_id,
                    image: Some(path),
                }));
            });
        });
        // The image, or while it downloads an empty square; without one, a
        // small "Add image" under the description.
        let (square, add_image) = if tag.has_image {
            let square = div()
                .id("tag-header-image")
                .group("tag-header-image")
                .relative()
                .flex_none()
                .size(px(96.))
                .rounded_lg()
                .overflow_hidden()
                .cursor_pointer()
                .bg(t.bg_surface)
                .when_some(tag.image_path.clone(), |square, path| {
                    square.child(
                        gpui::img(path)
                            .size_full()
                            .object_fit(gpui::ObjectFit::Cover),
                    )
                })
                .child(
                    div()
                        .absolute()
                        .top_1()
                        .right_1()
                        .rounded_sm()
                        .bg(t.bg_surface)
                        .invisible()
                        .group_hover("tag-header-image", |style| style.visible())
                        .child(Self::ghost_icon_button(
                            "tag-header-image-remove",
                            Icon::Close,
                            cx.listener(move |this, _, _, _| {
                                this.dispatch(AppCommand::Tags(TagCommand::SetImage {
                                    tag_id: remove_id.clone(),
                                    image: None,
                                }));
                            }),
                        )),
                )
                .on_click(choose);
            (Some(square), None)
        } else {
            let add = div()
                .id("tag-header-add-image")
                .px(px(9.))
                .text_sm()
                .text_color(t.text_muted)
                .cursor_pointer()
                .hover(|style| style.text_color(t.text_primary))
                .child("Add image")
                .on_click(choose);
            (None, Some(add))
        };
        div()
            .flex_1()
            .min_w_0()
            .flex()
            .items_center()
            .gap_3()
            .children(square)
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .key_context("TapeTagHeader")
                            .on_action(cx.listener(Self::save_tag_header))
                            .on_action(cx.listener(Self::cancel_tag_header))
                            .child(header.name.clone())
                            // The input is one line: the text wraps until it is clicked.
                            .map(|column| {
                                if description_focused {
                                    return column.child(header.description.clone());
                                }
                                let text = header.description.read(cx).text().to_owned();
                                let focus = header.description.read(cx).focus_handle(cx);
                                column.child(
                                    div()
                                        .id("tag-header-description")
                                        .px(px(8.))
                                        .py(px(6.))
                                        .border_1()
                                        .border_color(gpui::transparent_black())
                                        .rounded_sm()
                                        .cursor_text()
                                        .hover(|style| {
                                            style.bg(t.bg_input).border_color(t.border_input)
                                        })
                                        .text_size(px(14.))
                                        .line_height(px(19.))
                                        .map(|text_div| {
                                            if text.is_empty() {
                                                text_div
                                                    .text_color(t.text_muted)
                                                    .child("Add a description")
                                            } else {
                                                text_div.text_color(t.text_secondary).child(text)
                                            }
                                        })
                                        .on_click(move |_, window, cx| focus.focus(window, cx)),
                                )
                            })
                            .when(description_focused, |column| {
                                column.child(
                                    div()
                                        .px_2()
                                        .text_xs()
                                        .text_color(if count > DESCRIPTION_LIMIT {
                                            t.text_error
                                        } else {
                                            t.text_muted
                                        })
                                        .child(format!("{count} / {DESCRIPTION_LIMIT}")),
                                )
                            }),
                    )
                    // Outside the key context: Enter and Escape in the input never reach them.
                    .child(
                        div()
                            .py_1()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(play_buttons)
                            .children(add_image),
                    ),
            )
            .into_any_element()
    }

    pub(crate) fn render_sort_header(&self, cx: &mut Context<Self>) -> gpui::AnyElement {
        let t = theme();
        let sort = match &self.catalog_view {
            CatalogViewModel::Tracks(data) => data.sort,
            _ => FALLBACK_TRACK_SORT,
        };
        let sort_attribute = sort[0];
        div()
            .w_full()
            .h(px(28.))
            .flex()
            .items_center()
            .px_3()
            .gap_2()
            .border_b_1()
            .border_color(t.border)
            .text_sm()
            .text_color(t.text_secondary)
            // The row's status icon (20), its gap (gap_2 = 8) and the artwork (28).
            .child({
                let cell = div().w(px(20. + 8. + 28.)).flex_none();
                // A tag's own order: only a selection of one tag has one.
                if self
                    .tags_view
                    .selected_tags
                    .as_ref()
                    .is_some_and(|tags| tags.len() == 1)
                {
                    // It has no direction: no arrow, and a click while it
                    // sorts changes nothing.
                    let active = sort_attribute == TrackSortAttribute::TagOrder;
                    cell.id("sort-tag-order")
                        .truncate()
                        .cursor_pointer()
                        .when(active, |cell| cell.text_color(t.text_primary))
                        .child("#")
                        .on_click(cx.listener(move |this, _, _, cx| {
                            if !active {
                                this.update_sort(TrackSortAttribute::TagOrder);
                                cx.notify();
                            }
                        }))
                        .into_any_element()
                } else {
                    cell.into_any_element()
                }
            })
            .children(
                [
                    (TrackSortKey::Title, 0.38_f32),
                    (TrackSortKey::Album, 0.28_f32),
                    (TrackSortKey::Artist, 0.24_f32),
                ]
                .into_iter()
                .enumerate()
                .map(|(index, (attribute, basis))| {
                    let attribute = next_track_sort(attribute, sort_attribute);
                    let suffix = if same_track_sort_key(sort_attribute, attribute) {
                        sort_suffix(sort_attribute)
                    } else {
                        ""
                    };

                    div()
                        .id(("sort", index))
                        .flex_grow(1.)
                        .flex_basis(relative(basis))
                        .truncate()
                        .text_left()
                        .cursor_pointer()
                        .child(format!("{}{}", track_sort_label(attribute), suffix))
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
                        if matches!(sort_attribute, TrackSortAttribute::Duration(_)) {
                            sort_suffix(sort_attribute)
                        } else {
                            ""
                        },
                    ))
                    .on_click(cx.listener(|this, _, _, cx| {
                        let current = match &this.catalog_view {
                            CatalogViewModel::Tracks(data) => data.sort[0],
                            _ => FALLBACK_TRACK_SORT[0],
                        };
                        this.update_sort(next_track_sort(TrackSortKey::Duration, current));
                        cx.notify();
                    })),
            )
            .into_any_element()
    }
}

#[derive(Clone, Copy)]
enum TrackSortKey {
    Title,
    Album,
    Artist,
    Duration,
}

fn track_sort_label(attribute: TrackSortAttribute) -> &'static str {
    match attribute {
        TrackSortAttribute::TagOrder => "Order",
        TrackSortAttribute::Title(_) => "Title",
        TrackSortAttribute::Album(_) => "Album",
        TrackSortAttribute::Year(_) => "Year",
        TrackSortAttribute::Artist(_) => "Artist",
        TrackSortAttribute::TrackNumber(_) => "#",
        TrackSortAttribute::Duration(_) => "Duration",
    }
}

fn same_track_sort_key(left: TrackSortAttribute, right: TrackSortAttribute) -> bool {
    matches!(
        (left, right),
        (TrackSortAttribute::TagOrder, TrackSortAttribute::TagOrder)
            | (TrackSortAttribute::Title(_), TrackSortAttribute::Title(_))
            | (TrackSortAttribute::Album(_), TrackSortAttribute::Album(_))
            | (TrackSortAttribute::Year(_), TrackSortAttribute::Year(_))
            | (TrackSortAttribute::Artist(_), TrackSortAttribute::Artist(_))
            | (
                TrackSortAttribute::TrackNumber(_),
                TrackSortAttribute::TrackNumber(_),
            )
            | (
                TrackSortAttribute::Duration(_),
                TrackSortAttribute::Duration(_)
            )
    )
}

fn next_track_sort(key: TrackSortKey, current: TrackSortAttribute) -> TrackSortAttribute {
    let order = if matches!(
        (key, current),
        (TrackSortKey::Title, TrackSortAttribute::Title(_))
            | (TrackSortKey::Album, TrackSortAttribute::Album(_))
            | (TrackSortKey::Artist, TrackSortAttribute::Artist(_))
            | (TrackSortKey::Duration, TrackSortAttribute::Duration(_))
    ) {
        toggle_order(track_sort_order(current))
    } else {
        SortOrder::default()
    };

    match key {
        TrackSortKey::Title => TrackSortAttribute::Title(order),
        TrackSortKey::Album => TrackSortAttribute::Album(order),
        TrackSortKey::Artist => TrackSortAttribute::Artist(order),
        TrackSortKey::Duration => TrackSortAttribute::Duration(order),
    }
}

fn track_sort_order(attribute: TrackSortAttribute) -> SortOrder {
    match attribute {
        TrackSortAttribute::TagOrder => SortOrder::Up,
        TrackSortAttribute::Title(order)
        | TrackSortAttribute::Album(order)
        | TrackSortAttribute::Year(order)
        | TrackSortAttribute::Artist(order)
        | TrackSortAttribute::TrackNumber(order)
        | TrackSortAttribute::Duration(order) => order,
    }
}

fn toggle_order(order: SortOrder) -> SortOrder {
    match order {
        SortOrder::Up => SortOrder::Down,
        SortOrder::Down => SortOrder::Up,
    }
}

fn sort_suffix(attribute: TrackSortAttribute) -> &'static str {
    match track_sort_order(attribute) {
        SortOrder::Up => " ↑",
        SortOrder::Down => " ↓",
    }
}
