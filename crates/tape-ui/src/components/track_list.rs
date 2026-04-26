use gpui::prelude::*;
use gpui::{Context, div, px, relative};
use tape_app::{LibraryData, TrackData, TrackRowViewModel};

use crate::components::scrollbar::render_scrollbar;
use crate::components::uniform_list::uniform_list;
use crate::root::TapeRoot;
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
        let download_track_id = track.id.clone();
        let download_track_title = track.title.clone();
        let availability = track.availability;
        div()
            .id(("track-row", index))
            .w_full()
            .h(px(32.))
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
                    .w(t.duration_column_width)
                    .flex_none()
                    .truncate()
                    .text_left()
                    .child(track.duration_label.clone()),
            )
            .on_click(cx.listener(move |this, _, _, cx| {
                this.activate_track_from_view(track_id.clone());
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
        let entity = cx.entity().clone();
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
                    .child(uniform_list(
                        "track-scroll",
                        rows.len(),
                        px(32.),
                        self.track_scroll_handle.clone(),
                        move |index, _window, cx| {
                            entity.update(cx, |this, cx| {
                                this.render_track_row(index, &rows[index], cx)
                            })
                        },
                    ))
                    .child(render_scrollbar(
                        &base_handle,
                        &self.scrollbar_drag,
                        notify_id,
                    )),
            )
            .into_any_element()
    }
}
