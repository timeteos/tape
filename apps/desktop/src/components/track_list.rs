use gpui::prelude::*;
use gpui::{Context, ObjectFit, div, img, px, relative};
use tape_app::{CatalogViewModel, TrackRowViewModel, TracksViewModel};

use crate::components::scrollbar::render_scrollbar;
use crate::components::uniform_list::uniform_list;
use crate::helpers::format_millis;
use crate::root::TapeRoot;
use crate::theme::theme;

impl TapeRoot {
    fn track_data(&self) -> Option<&TracksViewModel> {
        match &self.catalog_view {
            CatalogViewModel::Tracks(data) => Some(data),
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
        let track_id = track.id.clone();
        let download_track_id = track.id.clone();
        let download_track_title = track.title.clone();
        let availability = track.availability.clone();
        let can_download = matches!(availability, tape_app::TrackAvailability::Remote);
        let duration = track
            .duration_ms
            .map(format_millis)
            .unwrap_or_else(|| "--:--".to_owned());

        div()
            .id(("track-row", index))
            .w_full()
            .h(px(36.))
            .relative()
            .px_3()
            .py_1()
            .bg(t.track_bg)
            .hover(|style| style.bg(theme().track_bg_hover))
            .border_b_1()
            .border_color(t.border)
            .cursor_pointer()
            .flex()
            .items_center()
            .gap_2()
            .child(track_artwork(track.artwork_path.clone()))
            .child(
                div()
                    .flex_grow()
                    .flex_basis(relative(0.38))
                    .truncate()
                    .text_left()
                    .child(track.title.clone()),
            )
            .child(
                div()
                    .flex_grow()
                    .flex_basis(relative(0.28))
                    .truncate()
                    .text_left()
                    .child(track.album.clone().unwrap_or_default()),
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
                    if can_download {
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
                    .child(duration),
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
                .child("No tracks found.")
                .into_any_element();
        }

        let notify_id = cx.entity().entity_id();
        let rows = track_data.rows.clone();
        let row_count = rows.len();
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
                    .child(format!("{row_count} tracks")),
            )
            .child(self.render_sort_header(cx))
            .child(
                div()
                    .flex_1()
                    .relative()
                    .overflow_hidden()
                    .child(uniform_list(
                        "track-scroll",
                        row_count,
                        px(36.),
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

    pub(crate) fn render_track_tag_menu_overlay(
        &self,
        _cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        div().into_any_element()
    }
}

fn track_artwork(path: Option<std::path::PathBuf>) -> gpui::AnyElement {
    let t = theme();
    let fallback = move || {
        div()
            .w(px(28.))
            .h(px(28.))
            .flex_none()
            .rounded_sm()
            .bg(t.artwork_fallback_bg)
            .flex()
            .items_center()
            .justify_center()
            .text_color(t.artwork_fallback_text)
            .text_xs()
            .child("♪")
            .into_any_element()
    };

    match path {
        Some(path) => div()
            .w(px(28.))
            .h(px(28.))
            .flex_none()
            .rounded_sm()
            .overflow_hidden()
            .child(
                img(path)
                    .size_full()
                    .object_fit(ObjectFit::Cover)
                    .with_fallback(fallback),
            )
            .into_any_element(),
        None => fallback(),
    }
}
