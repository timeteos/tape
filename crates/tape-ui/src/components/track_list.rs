use gpui::prelude::*;
use gpui::{Context, MouseButton, MouseDownEvent, ScrollWheelEvent, div, px, relative};
use tape_app::{LibraryData, TrackData, TrackRowViewModel};
use tape_core::TagId;

use crate::components::scrollbar::render_scrollbar;
use crate::components::uniform_list::uniform_list;
use crate::icons::Icon;
use crate::root::{TagMenuState, TapeRoot};
use crate::theme::theme;

impl TapeRoot {
    fn track_data(&self) -> Option<&TrackData> {
        match &self.library_view.data {
            LibraryData::Track(data) => Some(data),
            _ => None,
        }
    }

    pub(crate) fn render_track_row(
        &self,
        index: usize,
        track: &TrackRowViewModel,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        let t = theme();
        let is_selected = track.is_selected;
        let is_current = track.is_current;

        let bg = if is_selected {
            t.track_bg_selected
        } else if is_current {
            t.track_bg_current
        } else {
            t.track_bg
        };

        let track_id = track.id.clone();
        let row_track_id = track.id.clone();
        let tag_track_id = track.id.clone();
        let download_track_id = track.id.clone();
        let download_track_title = track.title.clone();
        let availability = track.availability;
        let tag_menu_open = self.tag_menu.as_ref().map(|m| &m.track_id) == Some(&track.id);
        let tagged = !track.tags.is_empty();
        div()
            .id(("track-row", index))
            .w_full()
            .h(px(32.))
            .relative()
            .px_3()
            .py_1()
            .bg(bg)
            .hover(|style| style.bg(theme().track_bg_hover))
            .border_b_1()
            .border_color(t.border)
            .cursor_pointer()
            .flex()
            .items_center()
            .gap_2()
            .child(
                div()
                    .flex_grow()
                    .flex_basis(relative(0.38))
                    .truncate()
                    .text_left()
                    .font_weight(if is_current {
                        gpui::FontWeight::SEMIBOLD
                    } else {
                        gpui::FontWeight::NORMAL
                    })
                    .child(track.title.clone()),
            )
            .child(
                div()
                    .flex_grow()
                    .flex_basis(relative(0.28))
                    .truncate()
                    .text_left()
                    .child(track.album.clone()),
            )
            .child(
                div()
                    .flex_grow()
                    .flex_basis(relative(0.24))
                    .truncate()
                    .text_left()
                    .child(track.artist.clone()),
            )
            .child(Self::download_status_button(
                ("track-download", index),
                availability,
                cx.listener(move |this, _, _, cx| {
                    cx.stop_propagation();
                    eprintln!(
                        "[tape-ui] track download button click track_id={} can_start_download={}",
                        download_track_id.0,
                        availability.can_start_download()
                    );
                    if availability.can_start_download() {
                        this.prompt_or_download_track(
                            download_track_id.clone(),
                            download_track_title.clone(),
                        );
                    }
                    cx.notify();
                }),
            ))
            .child(
                div()
                    .id(("track-tags", index))
                    .w(px(28.))
                    .h(px(28.))
                    .flex_none()
                    .rounded_md()
                    .cursor_pointer()
                    .flex()
                    .items_center()
                    .justify_center()
                    .bg(if tag_menu_open || tagged {
                        t.bg_active
                    } else {
                        t.bg_base
                    })
                    .hover(|style| style.bg(theme().bg_muted))
                    .child(Self::icon_image(Icon::PanelTags, 16.))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, event: &MouseDownEvent, _, cx| {
                            cx.stop_propagation();
                            let was_open = this.tag_menu.as_ref().map(|m| &m.track_id) == Some(&tag_track_id);
                            this.tag_menu = if was_open {
                                None
                            } else {
                                Some(TagMenuState {
                                    track_id: tag_track_id.clone(),
                                    position: event.position,
                                })
                            };
                            eprintln!(
                                "[tape-ui] track tag icon mouse_down track_id={} was_open={} now_open={}",
                                tag_track_id.0,
                                was_open,
                                !was_open
                            );
                            cx.notify();
                        }),
                    ),
            )
            .child(
                div()
                    .w(t.duration_column_width)
                    .flex_none()
                    .truncate()
                    .text_left()
                    .child(track.duration_label.clone()),
            )
            .on_click(cx.listener(move |this, _, _, cx| {
                eprintln!(
                    "[tape-ui] track row click track_id={} closing_tag_menu={}",
                    row_track_id.0,
                    this.tag_menu.is_some()
                );
                this.tag_menu = None;
                this.activate_track_from_view(track_id.clone());
                cx.notify();
            }))
            .into_any_element()
    }

    fn render_track_tag_menu(
        &self,
        index: usize,
        track: &TrackRowViewModel,
        position: gpui::Point<gpui::Pixels>,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        let t = theme();
        let selected = track.tags.clone();
        let mut tags = self.tags_view.tags.clone();
        tags.sort_by(|left, right| {
            let left_selected = selected.iter().any(|id| id == &left.id);
            let right_selected = selected.iter().any(|id| id == &right.id);
            right_selected
                .cmp(&left_selected)
                .then_with(|| right.last_used.cmp(&left.last_used))
                .then_with(|| left.name.to_lowercase().cmp(&right.name.to_lowercase()))
                .then_with(|| left.id.cmp(&right.id))
        });
        let track_id_for_new = track.id.clone();

        div()
            .id(("track-tag-menu", index))
            .absolute()
            .left(position.x - px(270.))
            .top(position.y)
            .w(px(260.))
            .max_h(px(340.))
            .overflow_y_scroll()
            .bg(t.bg_surface)
            .border_1()
            .border_color(t.border_modal)
            .rounded_md()
            .shadow_lg()
            .py_1()
            .on_click(|_, _, cx| {
                eprintln!("[tape-ui] track tag menu container click");
                cx.stop_propagation();
            })
            .child(
                div()
                    .id(("track-tag-menu-new", index))
                    .px_3()
                    .py_2()
                    .cursor_pointer()
                    .hover(|style| style.bg(theme().bg_muted))
                    .child("New tag")
                    .on_click(cx.listener(move |this, _, _, cx| {
                        cx.stop_propagation();
                        eprintln!(
                            "[tape-ui] track tag menu new-tag click track_id={}",
                            track_id_for_new.0
                        );
                        this.open_new_tag_modal(Some(track_id_for_new.clone()));
                        cx.notify();
                    })),
            )
            .children(tags.into_iter().enumerate().map(|(tag_index, tag)| {
                let track_id = track.id.clone();
                let tag_id = tag.id.clone();
                let checked = selected.iter().any(|id| id == &tag.id);
                Self::render_track_tag_menu_item(
                    index, tag_index, track_id, tag_id, tag.name, checked, cx,
                )
            }))
            .into_any_element()
    }

    fn render_track_tag_menu_item(
        row_index: usize,
        tag_index: usize,
        track_id: tape_core::TrackId,
        tag_id: TagId,
        name: String,
        checked: bool,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        let t = theme();
        div()
            .id((
                "track-tag-menu-item",
                row_index.saturating_mul(10_000) + tag_index,
            ))
            .px_3()
            .py_2()
            .cursor_pointer()
            .hover(|style| style.bg(theme().bg_muted))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(
                        div()
                            .w(px(18.))
                            .flex_none()
                            .text_color(t.accent)
                            .child(if checked { "✓" } else { "" }),
                    )
                    .child(div().truncate().child(name)),
            )
            .on_click(cx.listener(move |this, _, _, cx| {
                cx.stop_propagation();
                eprintln!(
                    "[tape-ui] track tag menu item click track_id={} tag_id={} checked_before={}",
                    track_id.0, tag_id.0, checked
                );
                if let Err(error) = this
                    .app_shell
                    .toggle_track_tag(track_id.clone(), tag_id.clone())
                {
                    this.local_error = Some(error.message);
                }
                cx.notify();
            }))
            .into_any_element()
    }

    pub(crate) fn render_track_list(&self, cx: &mut Context<Self>) -> gpui::AnyElement {
        let t = theme();
        let Some(track_data) = self.track_data() else {
            return div().into_any_element();
        };

        if track_data.rows.is_empty() {
            return div()
                .flex_1()
                .flex()
                .items_center()
                .justify_center()
                .text_color(t.text_muted)
                .child("Import music with `tape-catalog-cli import <path>`.")
                .into_any_element();
        }

        let notify_id = cx.entity().entity_id();
        let rows = track_data.rows.clone();
        let list_rows = rows.clone();
        let published_row_count = rows.len();
        let total_count = track_data.total_count;
        let visible_start = track_data.visible_range.start;
        let visible_end = track_data.visible_range.end;
        let entity = cx.entity().clone();
        let range_entity = cx.entity().clone();
        let base_handle = self.track_scroll_handle.0.borrow().base_handle.clone();

        div()
            .flex_1()
            .flex()
            .flex_col()
            .gap_2()
            .overflow_hidden()
            .child(
                div()
                    .text_sm()
                    .text_color(t.text_muted)
                    .child(format!("{} tracks", track_data.total_count)),
            )
            .child(self.render_sort_header(cx))
            .child(
                div()
                    .flex_1()
                    .relative()
                    .overflow_hidden()
                    .child(
                        uniform_list(
                            "track-scroll",
                            total_count,
                            px(32.),
                            self.track_scroll_handle.clone(),
                            move |index, _window, cx| {
                                entity.update(cx, |this, cx| {
                                    let row_index = index.saturating_sub(visible_start);
                                    if (visible_start..visible_end).contains(&index)
                                        && row_index < list_rows.len()
                                    {
                                        this.render_track_row(index, &list_rows[row_index], cx)
                                    } else {
                                        div()
                                            .id(("track-row-placeholder", index))
                                            .w_full()
                                            .h(px(32.))
                                            .border_b_1()
                                            .border_color(theme().border)
                                            .into_any_element()
                                    }
                                })
                            },
                        )
                        .on_visible_range(move |range, _window, cx| {
                            let _ = range_entity.update(cx, |this, _cx| {
                                let covered =
                                    range.start >= visible_start && range.end <= visible_end;
                                if this.last_library_track_request.as_ref() == Some(&range)
                                    && covered
                                {
                                    return;
                                }
                                eprintln!(
                                    "[tape-ui] library track viewport request range={}..{} published={}..{} rows={} total={} covered={}",
                                    range.start,
                                    range.end,
                                    visible_start,
                                    visible_end,
                                    published_row_count,
                                    total_count,
                                    covered
                                );
                                this.last_library_track_request = Some(range.clone());
                                if let Err(error) = this
                                    .app_shell
                                    .set_library_track_visible_range(range.start, range.end)
                                {
                                    this.local_error = Some(error.message);
                                }
                            });
                        }),
                    )
                    .child(render_scrollbar(
                        &base_handle,
                        &self.scrollbar_drag,
                        notify_id,
                    )),
            )
            .into_any_element()
    }

    pub(crate) fn render_track_tag_menu_overlay(&self, cx: &mut Context<Self>) -> gpui::AnyElement {
        let Some(tag_menu) = self.tag_menu.as_ref() else {
            return div().into_any_element();
        };
        let Some((index, track)) = self.track_data().and_then(|data| {
            data.rows
                .iter()
                .enumerate()
                .find(|(_, track)| track.id == tag_menu.track_id)
        }) else {
            return div().into_any_element();
        };

        eprintln!(
            "[tape-ui] rendering root track tag menu track_id={} row_index={}",
            track.id.0, index
        );

        let position = tag_menu.position;

        div()
            .id("tag-menu-overlay")
            .absolute()
            .top_0()
            .left_0()
            .right_0()
            .bottom_0()
            .on_click(cx.listener(|this, _, _, cx| {
                cx.stop_propagation();
                this.tag_menu = None;
                cx.notify();
            }))
            .on_scroll_wheel(cx.listener(|_, _: &ScrollWheelEvent, _, cx| {
                cx.stop_propagation();
            }))
            .child(self.render_track_tag_menu(index, track, position, cx))
            .into_any_element()
    }
}
