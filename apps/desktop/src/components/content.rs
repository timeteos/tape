use gpui::prelude::*;
use gpui::{Context, Focusable, Window, div, px, rems};

use tape_app::{
    AppCommand, CatalogViewModel, Order, Page, TagCommand, clicked_sort, default_track_sort,
};
use tape_core::{TrackSort, TrackSortOrder};

use crate::components::rail::catalog_gutters;
use crate::components::sort_header::{
    ALBUM_BASIS, ARTIST_BASIS, LEADING_WIDTH, NUMBER_WIDTH, SortMark, TAG_BUTTON_WIDTH,
    TITLE_BASIS, YEAR_WIDTH, fixed, growing, sort_header_cell, sort_mark, sort_row,
    track_column_visible,
};
use crate::components::ui::{
    Key, OnClick, StripForm, ghost_icon_button, h_flex, key_strip, link_button, mono,
};
use crate::icons::Icon;
use crate::root::TapeRoot;
use crate::root::tags::{DESCRIPTION_LIMIT, collapsed};
use crate::theme::theme;

impl TapeRoot {
    /// Header row of the library listings (40px): "All music", or the
    /// selected tags, with the size of the listing, then Play and Shuffle
    /// for what is listed. The sort is in the row under it. With a selection, its
    /// back arrow clears it, as the tags panel's "Reset" does; one tag is
    /// edited in place.
    pub(crate) fn render_content_header(
        &self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<gpui::AnyElement> {
        // Home has no header: the listing under it, with its title and Play
        // buttons, is not shown.
        if self.home_view.is_some() {
            return None;
        }
        let totals = self.catalog_view.listing()?.totals;
        let selected = self.listed_tags();
        let title = match selected {
            None => "All music".to_owned(),
            Some([]) => "Untagged".to_owned(),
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
        // Inside the gutters, padded as the sort row under it, with no line
        // between them.
        let row = h_flex()
            .w_full()
            .h(px(40.))
            .px(px(12.))
            .flex_none()
            .gap_3()
            .when(selected.is_some(), |row| {
                row.child(ghost_icon_button(
                    "tag-header-back",
                    Icon::ArrowLeft,
                    cx.listener(|this, _, _, cx| {
                        this.set_tag_filter(None);
                        cx.notify();
                    }),
                ))
            });
        let row = match tag.zip(self.tag_header.as_ref()) {
            Some((tag, header)) => row.child(self.render_tag_header_edit(tag, header, window, cx)),
            None => row
                .child(
                    div()
                        .min_w_0()
                        .truncate()
                        .text_size(rems(15. / 16.))
                        .font_weight(gpui::FontWeight::SEMIBOLD)
                        .text_color(t.text_primary)
                        .child(title),
                )
                .children(self.render_listing_summary())
                .child(div().flex_1()),
        };
        let row = row.child(self.render_play_buttons(
            "content-play",
            totals.downloaded_bytes > 0,
            None,
            cx,
        ));
        Some(
            catalog_gutters(div().w_full().flex_none())
                .child(row)
                .into_any_element(),
        )
    }

    /// The image, name and description of the one selected tag, edited in
    /// place, in the header row.
    fn render_tag_header_edit(
        &self,
        tag: &tape_app::TagViewModel,
        header: &crate::root::tags::TagHeader,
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
        // small "Add image" after the description.
        let (thumbnail, add_image) = if tag.has_image {
            let thumbnail = div()
                .id("tag-header-image")
                .group("tag-header-image")
                .relative()
                .flex_none()
                .size(px(40.))
                .rounded_sm()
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
                        .top_0()
                        .right_0()
                        .rounded_sm()
                        .bg(t.bg_surface)
                        .invisible()
                        .group_hover("tag-header-image", |style| style.visible())
                        .child(ghost_icon_button(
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
            (Some(thumbnail), None)
        } else {
            (
                None,
                Some(link_button(
                    "tag-header-add-image",
                    "Add image",
                    Some(Box::new(choose)),
                )),
            )
        };
        let description = if description_focused {
            h_flex()
                .flex_1()
                .min_w_0()
                .gap_2()
                .child(div().flex_1().min_w_0().child(header.description.clone()))
                .child(
                    mono(div())
                        .flex_none()
                        .text_size(rems(11. / 16.))
                        .text_color(if count > DESCRIPTION_LIMIT {
                            t.text_error
                        } else {
                            t.text_muted
                        })
                        .child(format!("{count} / {DESCRIPTION_LIMIT}")),
                )
                .into_any_element()
        } else {
            let text = header.description.read(cx).text().to_owned();
            let focus = header.description.read(cx).focus_handle(cx);
            div()
                .id("tag-header-description")
                .flex_1()
                .min_w_0()
                .truncate()
                .px(px(8.))
                .py(px(4.))
                .border_1()
                .border_color(gpui::transparent_black())
                .rounded_sm()
                .cursor_text()
                .hover(|style| style.bg(t.bg_input).border_color(t.border_input))
                .text_sm()
                .map(|text_div| {
                    if text.is_empty() {
                        text_div.text_color(t.text_faint).child("Add a description")
                    } else {
                        text_div.text_color(t.text_faint).child(text)
                    }
                })
                .on_click(move |_, window, cx| focus.focus(window, cx))
                .into_any_element()
        };
        h_flex()
            .flex_1()
            .min_w_0()
            .gap_2()
            .children(thumbnail)
            .child(mono(div()).flex_none().text_color(t.text_faint).child("#"))
            // The inputs are one line each: the description shows as text
            // until it is clicked.
            .child(
                h_flex()
                    .key_context("TapeTagHeader")
                    .on_action(cx.listener(Self::save_tag_header))
                    .on_action(cx.listener(Self::cancel_tag_header))
                    .flex_1()
                    .min_w_0()
                    .gap_2()
                    .child(div().w(px(200.)).flex_none().child(header.name.clone()))
                    .children(self.render_listing_summary())
                    .child(description),
            )
            .children(add_image)
            .into_any_element()
    }

    /// The size of what is listed, in the header row: "185 albums · 141 h ·
    /// 32.7 GB".
    fn render_listing_summary(&self) -> Option<gpui::AnyElement> {
        let parts = self.listing_summary()?;
        Some(
            mono(div())
                .flex_none()
                .text_size(rems(11. / 16.))
                .text_color(theme().text_faint)
                .child(parts.join(" · "))
                .into_any_element(),
        )
    }

    pub(crate) fn render_sort_header(&self, cx: &mut Context<Self>) -> gpui::AnyElement {
        let t = theme();
        let sort = match &self.catalog_view {
            CatalogViewModel::Tracks(data) => data.sort,
            _ => default_track_sort(),
        };
        // A column of the sort: its click builds the sort it asks for.
        let column = |index: usize, key: TrackSort| {
            let next = clicked_sort(&sort, key);
            sort_header_cell(
                ("sort", index),
                track_sort_label(key),
                sort_mark(&sort, key),
                cx.listener(move |this, _, _, cx| {
                    this.update_sort(next);
                    cx.notify();
                }),
            )
        };
        let visible = |key| track_column_visible(self.settings.columns, key);
        let header = sort_row()
            .child({
                let cell = div().w(px(LEADING_WIDTH)).flex_none();
                // A tag's own order: only a selection of one tag has one.
                if self.listed_tags().is_some_and(|tags| tags.len() == 1) {
                    // It has no direction: no arrow, and a click while it
                    // sorts first changes nothing.
                    let mark = sort_mark(&sort, TrackSort::TagOrder).map(|mark| SortMark {
                        ascending: None,
                        ..mark
                    });
                    let first = mark.is_some_and(|mark| mark.rank == 1);
                    cell.child(sort_header_cell(
                        "sort-tag-order",
                        "#",
                        mark,
                        cx.listener(move |this, _, _, cx| {
                            if !first {
                                this.update_sort(TrackSortOrder::new(TrackSort::TagOrder, true));
                                cx.notify();
                            }
                        }),
                    ))
                    .into_any_element()
                } else {
                    cell.into_any_element()
                }
            })
            .child(growing(column(0, TrackSort::Title), TITLE_BASIS))
            .when(visible(TrackSort::Album), |header| {
                header.child(growing(column(1, TrackSort::Album), ALBUM_BASIS))
            })
            .when(visible(TrackSort::Artist), |header| {
                header.child(growing(column(2, TrackSort::Artist), ARTIST_BASIS))
            })
            .when(visible(TrackSort::Year), |header| {
                header.child(fixed(column(3, TrackSort::Year), px(YEAR_WIDTH)))
            })
            .when(visible(TrackSort::TrackNumber), |header| {
                header.child(fixed(column(4, TrackSort::TrackNumber), px(NUMBER_WIDTH)))
            })
            // The row's tag button.
            .child(div().w(px(TAG_BUTTON_WIDTH)).flex_none())
            .when(visible(TrackSort::Duration), |header| {
                header.child(fixed(
                    column(5, TrackSort::Duration),
                    t.duration_column_width,
                ))
            });
        catalog_gutters(div()).child(header).into_any_element()
    }

    /// The Play and Shuffle buttons of the view shown, for a place that has
    /// the unique `id_prefix`; both disabled unless `enabled`.
    pub(crate) fn render_play_buttons(
        &self,
        id_prefix: &'static str,
        enabled: bool,
        panel_page: Option<&Page>,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        key_strip(
            StripForm::Bordered,
            [
                (false, Icon::PlayerPlay, "Play"),
                (true, Icon::Shuffle, "Shuffle"),
            ]
            .map(|(random, icon, label)| {
                let panel_page = panel_page.cloned();
                let key = Key::new(
                    (id_prefix, random as usize),
                    enabled.then(|| -> OnClick {
                        Box::new(cx.listener(move |this, _, _, cx| {
                            let order = if random {
                                Order::Random
                            } else {
                                Order::Canonic
                            };
                            this.play(order, panel_page.as_ref());
                            cx.notify();
                        }))
                    }),
                )
                .icon(icon)
                .label(label)
                .grow();
                if random { key } else { key.primary() }
            }),
        )
        // Two keys of the same width.
        .w(px(172.))
        .into_any_element()
    }
}

fn track_sort_label(key: TrackSort) -> &'static str {
    match key {
        TrackSort::TagOrder => "Order",
        TrackSort::Title => "Title",
        TrackSort::Album => "Album",
        TrackSort::Year => "Year",
        TrackSort::Artist => "Artist",
        TrackSort::TrackNumber => "#",
        TrackSort::Duration => "Duration",
    }
}
