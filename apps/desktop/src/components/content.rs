use gpui::prelude::*;
use gpui::{Context, div, px, relative};

use tape_app::{CatalogViewModel, FALLBACK_TRACK_SORT, SortOrder, TrackSortAttribute};

use crate::icons::Icon;
use crate::root::TapeRoot;
use crate::theme::theme;

impl TapeRoot {
    /// Title header for the selected tags. Only rendered in library listings
    /// while a tag selection is active. Its back arrow clears the selection,
    /// as the tags panel's "Reset" does.
    pub(crate) fn render_content_header(&self, cx: &mut Context<Self>) -> Option<gpui::AnyElement> {
        if !matches!(
            self.catalog_view,
            CatalogViewModel::Tracks(_)
                | CatalogViewModel::Albums(_)
                | CatalogViewModel::Artists(_)
        ) {
            return None;
        }
        let selected = self.tags_view.selected_tags.as_ref()?;
        let title = if selected.is_empty() {
            "Untagged".to_owned()
        } else {
            self.tags_view
                .tags
                .iter()
                .filter(|tag| selected.contains(&tag.id))
                .map(|tag| tag.name.as_str())
                .collect::<Vec<_>>()
                .join(" & ")
        };
        let t = theme();
        let tag = (selected.len() == 1)
            .then(|| self.tags_view.tags.iter().find(|tag| tag.id == selected[0]))
            .flatten();
        Some(
            div()
                .w_full()
                .flex_none()
                .px_4()
                .pt_4()
                .pb_2()
                .flex()
                .flex_col()
                .child(
                    div()
                        .w_full()
                        .flex()
                        .items_center()
                        .gap_2()
                        .child(Self::ghost_icon_button(
                            "tag-header-back",
                            Icon::ArrowLeft,
                            cx.listener(|this, _, _, cx| {
                                this.set_tag_filter(None);
                                cx.notify();
                            }),
                        ))
                        .when_some(tag.and_then(|tag| tag.image_path.clone()), |row, path| {
                            row.child(
                                gpui::img(path)
                                    .size(px(96.))
                                    .rounded_lg()
                                    .object_fit(gpui::ObjectFit::Cover),
                            )
                        })
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .flex()
                                .flex_col()
                                .gap_2()
                                .child(
                                    div()
                                        .text_size(px(20.))
                                        .font_weight(gpui::FontWeight::SEMIBOLD)
                                        .text_color(t.text_primary)
                                        .child(title),
                                )
                                .when_some(
                                    tag.and_then(|tag| tag.description.clone()),
                                    |column, text| {
                                        column.child(
                                            div()
                                                .text_sm()
                                                .text_color(t.text_secondary)
                                                .child(text),
                                        )
                                    },
                                ),
                        ),
                )
                .into_any_element(),
        )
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
