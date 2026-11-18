use gpui::prelude::*;
use gpui::{Context, Focusable, Window, div, px, rems};

use tape_app::{AppCommand, CatalogViewModel, TagCommand, clicked_sort, default_track_sort};
use tape_core::{TrackSort, TrackSortOrder};

use crate::components::rail::list_rail_padding;
use crate::components::sort_header::{
    ALBUM_BASIS, ARTIST_BASIS, LEADING_WIDTH, NUMBER_WIDTH, SortMark, TAG_BUTTON_WIDTH,
    TITLE_BASIS, YEAR_WIDTH, fixed, growing, sort_header_cell, sort_mark, track_column_visible,
};
use crate::components::ui::{OnClick, ghost_icon_button, h_flex, play_button, v_flex};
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
        let buttons = self.render_play_buttons("content-play", totals.downloaded_bytes > 0, cx);
        let row = h_flex().w_full().gap_2().when(selected.is_some(), |row| {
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
            Some((tag, header)) => {
                row.child(self.render_tag_header_edit(tag, header, buttons, window, cx))
            }
            None => row
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .text_xl()
                        .font_weight(gpui::FontWeight::SEMIBOLD)
                        .text_color(t.text_primary)
                        .child(title),
                )
                .child(buttons),
        };
        Some(
            v_flex()
                .w_full()
                .flex_none()
                .px(px(16.))
                .pt(px(16.))
                .pb(px(8.))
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
        h_flex()
            .flex_1()
            .min_w_0()
            .gap_3()
            .children(square)
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .child(
                        v_flex()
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
                                        .text_sm()
                                        .line_height(rems(19. / 16.))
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
                                        .px(px(8.))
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
                        h_flex()
                            .py(px(4.))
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
        h_flex()
            .w_full()
            .h(px(28.))
            .map(|header| list_rail_padding(header, self.settings.rail_side))
            .gap(px(8.))
            .border_b_1()
            .border_color(t.border)
            .text_sm()
            .text_color(t.text_secondary)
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
            })
            .into_any_element()
    }

    /// The Play and Shuffle buttons of the view shown, for a place that has
    /// the unique `id_prefix`; both disabled unless `enabled`.
    pub(crate) fn render_play_buttons(
        &self,
        id_prefix: &'static str,
        enabled: bool,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        div()
            .flex_none()
            .flex()
            .gap_2()
            .children(
                [
                    (false, Icon::PlayerPlay, "Play"),
                    (true, Icon::Shuffle, "Shuffle"),
                ]
                .map(|(random, icon, label)| {
                    play_button(
                        (id_prefix, random as usize),
                        icon,
                        label,
                        !random,
                        enabled.then(|| -> OnClick {
                            Box::new(cx.listener(move |this, _, _, cx| {
                                this.play_view(random);
                                cx.notify();
                            }))
                        }),
                    )
                }),
            )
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
