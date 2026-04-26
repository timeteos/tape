use std::time::Instant;

use gpui::prelude::*;
use gpui::{Context, div, px, relative};
use tape_app::{LibraryData, TrackData, TrackRowViewModel};

use crate::components::scrollbar::render_scrollbar;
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
        let availability = track.availability;
        div()
            .id(("track-row", index))
            .w_full()
            .min_h(px(32.))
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
                        if let Err(error) = this
                            .app_shell
                            .download_track_from_main_node(download_track_id.clone())
                        {
                            this.local_error = Some(error.message);
                        }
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
        let render_start = Instant::now();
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

        let result = div()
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
                        div()
                            .id("track-scroll")
                            .size_full()
                            .overflow_y_scroll()
                            .track_scroll(&self.scroll_handle)
                            // TODO(ui-maint): virtualize this list before pointing it at large libraries.
                            .child({
                                let rows_start = Instant::now();
                                let row_count = track_data.rows.len();
                                let children = div().w_full().flex().flex_col().children(
                                    track_data.rows.iter().enumerate().map(|(index, track)| {
                                        self.render_track_row(index, track, cx)
                                    }),
                                );
                                let rows_elapsed = rows_start.elapsed();
                                if rows_elapsed.as_millis() > 2 {
                                    eprintln!(
                                        "[perf] render_track_rows: {row_count} rows in {:.2}ms",
                                        rows_elapsed.as_secs_f64() * 1000.0
                                    );
                                }
                                children
                            }),
                    )
                    .child(render_scrollbar(
                        &self.scroll_handle,
                        &self.scrollbar_drag,
                        notify_id,
                    )),
            );

        let total_elapsed = render_start.elapsed();
        if total_elapsed.as_millis() > 2 {
            eprintln!(
                "[perf] render_track_list total: {:.2}ms",
                total_elapsed.as_secs_f64() * 1000.0
            );
        }

        result.into_any_element()
    }
}
