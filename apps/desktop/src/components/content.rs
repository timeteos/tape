use gpui::prelude::*;
use gpui::{Context, div, px, relative};
use tape_app::{
    AppCommand, CatalogGroupSort, CatalogViewModel, DEFAULT_TRACK_SORT, FALLBACK_TRACK_SORT,
    SortOrder, TrackSortAttribute,
};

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
                        [
                            CatalogGroupSort::Track(DEFAULT_TRACK_SORT),
                            CatalogGroupSort::Album([Default::default(), Default::default()]),
                            CatalogGroupSort::Artist,
                        ]
                        .into_iter()
                        .enumerate()
                        .map(|(index, group_by)| {
                            let t = theme();
                            let is_selected = same_group(self.library_group_by(), group_by);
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
                                .child(group_label(group_by))
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.set_catalog_query(group_by, 0..200);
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
                    .when(!self.search_view.query.is_empty(), |this| {
                        let t = theme();
                        this.child(
                            div()
                                .px_2()
                                .py_1()
                                .bg(t.bg_muted)
                                .rounded_md()
                                .text_sm()
                                .child(format!("\"{}\"", self.search_view.query)),
                        )
                    })
                    .when(!self.search_view.query.is_empty(), |this| {
                        this.child(Self::header_button(
                            "clear-search",
                            "Clear",
                            false,
                            cx.listener(|this, _, _, cx| {
                                this.search_query.clear();
                                this.search_draft.clear();
                                this.dispatch(AppCommand::SetSearchQuery(String::new()));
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
            .text_sm()
            .text_color(t.text_secondary)
            .child(div().w(px(28.)).flex_none())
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

fn group_label(group: CatalogGroupSort) -> &'static str {
    match group {
        CatalogGroupSort::Track(_) => "Tracks",
        CatalogGroupSort::Album(_) => "Albums",
        CatalogGroupSort::Artist => "Artists",
    }
}

fn same_group(left: CatalogGroupSort, right: CatalogGroupSort) -> bool {
    matches!(
        (left, right),
        (CatalogGroupSort::Track(_), CatalogGroupSort::Track(_))
            | (CatalogGroupSort::Album(_), CatalogGroupSort::Album(_))
            | (CatalogGroupSort::Artist, CatalogGroupSort::Artist)
    )
}

fn track_sort_label(attribute: TrackSortAttribute) -> &'static str {
    match attribute {
        TrackSortAttribute::Title(_) => "Title",
        TrackSortAttribute::Album(_) => "Album",
        TrackSortAttribute::AlbumReleaseDate(_) => "Release",
        TrackSortAttribute::Artist(_) => "Artist",
        TrackSortAttribute::TrackNumber(_) => "#",
        TrackSortAttribute::Duration(_) => "Duration",
    }
}

fn same_track_sort_key(left: TrackSortAttribute, right: TrackSortAttribute) -> bool {
    matches!(
        (left, right),
        (TrackSortAttribute::Title(_), TrackSortAttribute::Title(_))
            | (TrackSortAttribute::Album(_), TrackSortAttribute::Album(_))
            | (
                TrackSortAttribute::AlbumReleaseDate(_),
                TrackSortAttribute::AlbumReleaseDate(_),
            )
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
        TrackSortAttribute::Title(order)
        | TrackSortAttribute::Album(order)
        | TrackSortAttribute::AlbumReleaseDate(order)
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
