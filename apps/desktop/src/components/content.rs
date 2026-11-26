use gpui::prelude::*;
use gpui::{Context, Focusable, Window, div, px, rems};

use tape_app::{
    AppCommand, CatalogViewModel, Order, Page, TagCommand, clicked_sort, default_track_sort,
};
use tape_core::{TrackSort, TrackSortOrder};

use crate::components::album_detail::ALBUM_ARTWORK_SIZE;
use crate::components::home::empty_picture;
use crate::components::rail::catalog_gutters;
use crate::components::sort_header::{
    ALBUM_BASIS, ARTIST_BASIS, LEADING_WIDTH, NUMBER_WIDTH, SortMark, TAG_BUTTON_WIDTH,
    TITLE_BASIS, YEAR_WIDTH, fixed, growing, sort_header_cell, sort_mark, sort_row,
    track_column_visible,
};
use crate::components::tooltip::Tooltip;
use crate::components::ui::{
    Key, OnClick, StripForm, ghost_icon_button, h_flex, key_strip, mono, v_flex,
};
use crate::icons::Icon;
use crate::root::TapeRoot;
use crate::root::tags::{DESCRIPTION_LIMIT, collapsed};
use crate::theme::theme;

impl TapeRoot {
    /// A compact library header or an album-style tag header above the sort row.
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
        let play = self.render_play_buttons("content-play", totals.downloaded_bytes > 0, None, cx);
        let heading = |title, large| {
            div()
                .min_w_0()
                .truncate()
                .when(large, |title| title.text_2xl())
                .when(!large, |title| title.text_size(rems(15. / 16.)))
                .font_weight(gpui::FontWeight::SEMIBOLD)
                .text_color(t.text_primary)
                .child(title)
        };
        let row = h_flex().w_full().flex_none().px(px(12.));
        let row = if selected.is_none() {
            row.h(px(40.))
                .gap_3()
                .child(heading(title, false))
                .children(self.render_listing_summary())
                .child(div().flex_1())
                .child(play)
        } else {
            let row = row.py(px(12.)).gap_4();
            if let Some((tag, header)) = tag.zip(self.tag_header.as_ref()) {
                let size = self.tag_artwork_size(window);
                row.child(self.render_tag_artwork(tag, size, cx))
                    .child(self.render_tag_header_edit(header, play, window, cx))
            } else {
                row.child(
                    v_flex()
                        .flex_1()
                        .min_w_0()
                        .gap_2()
                        .child(heading(title, true))
                        .children(self.render_listing_summary())
                        .child(play),
                )
            }
        };
        Some(
            catalog_gutters(div().w_full().flex_none())
                .child(row)
                .into_any_element(),
        )
    }

    fn tag_artwork_size(&self, window: &Window) -> f32 {
        let width = self.catalog_width(window) - self.side_panel_width(window).unwrap_or(px(0.));
        // Leave room for the pinned header's controls and for the tracks below it.
        ALBUM_ARTWORK_SIZE
            .min((width.as_f32() - 250.).max(96.))
            .min((window.viewport_size().height.as_f32() - 520.).max(96.))
    }

    fn render_tag_artwork(
        &self,
        tag: &tape_app::TagViewModel,
        size: f32,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        let t = theme();
        let tag_id = tag.id.clone();
        let remove_id = tag.id.clone();
        let picture = match tag.image_path.clone() {
            Some(path) => gpui::img(path)
                .size_full()
                .object_fit(gpui::ObjectFit::Cover)
                .into_any_element(),
            None => empty_picture(
                div().size_full(),
                mono(div())
                    .text_xl()
                    .text_color(t.text_faint)
                    .child("#")
                    .into_any_element(),
            ),
        };
        div()
            .id("tag-header-image")
            .group("tag-header-image")
            .relative()
            .flex_none()
            .size(px(size))
            .rounded_lg()
            .overflow_hidden()
            .cursor_pointer()
            .tooltip(Tooltip::builder(
                if tag.has_image {
                    "Change image"
                } else {
                    "Add image"
                }
                .into(),
                Vec::new(),
            ))
            .child(picture)
            .when(tag.has_image, |picture| {
                picture.child(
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
                            cx.listener(move |this, _, _, cx| {
                                cx.stop_propagation();
                                this.dispatch(AppCommand::Tags(TagCommand::SetImage {
                                    tag_id: remove_id.clone(),
                                    image: None,
                                }));
                            }),
                        )),
                )
            })
            .on_click(cx.listener(move |this, _, _, cx| {
                let tag_id = tag_id.clone();
                this.choose_image(cx, move |this, path, _| {
                    this.dispatch(AppCommand::Tags(TagCommand::SetImage {
                        tag_id,
                        image: Some(path),
                    }));
                });
            }))
            .into_any_element()
    }

    /// The editable title and description beside the tag artwork.
    fn render_tag_header_edit(
        &self,
        header: &crate::root::tags::TagHeader,
        play: gpui::AnyElement,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        let t = theme();
        let count = collapsed(header.description.read(cx).text())
            .chars()
            .count();
        let description_focused = header
            .description
            .read(cx)
            .focus_handle(cx)
            .is_focused(window);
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
        v_flex()
            .key_context("TapeTagHeader")
            .on_action(cx.listener(Self::save_tag_header))
            .on_action(cx.listener(Self::cancel_tag_header))
            .flex_1()
            .min_w_0()
            .gap_2()
            .child(
                h_flex()
                    .max_w(px(420.))
                    .gap_2()
                    .child(
                        mono(div())
                            .flex_none()
                            .text_2xl()
                            .text_color(t.text_faint)
                            .child("#"),
                    )
                    .child(div().flex_1().min_w_0().child(header.name.clone())),
            )
            .children(self.render_listing_summary())
            .child(div().max_w(px(480.)).child(description))
            .child(play)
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
        let (sort, version) = match &self.catalog_view {
            CatalogViewModel::Tracks(data) => (data.sort, Some(data.window.metadata.version)),
            _ => (default_track_sort(), None),
        };
        // A column of the sort: its click builds the sort it asks for.
        let column = |index: usize, key: TrackSort| {
            let next = clicked_sort(&sort, key);
            sort_header_cell(
                ("sort", index),
                track_sort_label(key),
                sort_mark(&sort, key),
                cx.listener(move |this, _, _, cx| {
                    if let Some(version) = version {
                        this.update_sort(version, next);
                        cx.notify();
                    }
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
                            if !first && let Some(version) = version {
                                this.update_sort(
                                    version,
                                    TrackSortOrder::new(TrackSort::TagOrder, true),
                                );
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
                header.child(fixed(
                    column(3, TrackSort::year_column(&sort)),
                    px(YEAR_WIDTH),
                ))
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
        let version = self.catalog_view.version();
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
                            this.play(order, panel_page.as_ref(), version);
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
        TrackSort::AlbumYear => "Album year",
        TrackSort::Artist => "Artist",
        TrackSort::TrackNumber => "#",
        TrackSort::Duration => "Duration",
    }
}
