use gpui::prelude::*;
use gpui::{Context, ObjectFit, div, img, px, relative};
use tape_app::{CatalogViewModel, TrackRowViewModel, TracksViewModel};
use tape_core::{TagId, TrackId};

use crate::components::scrollbar::render_scrollbar;
use crate::components::uniform_list::uniform_list;
use crate::helpers::format_millis;
use crate::icons::Icon;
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
        let tag_menu_track_id = track.id.clone();
        let tag_menu_track_title = track.title.clone();
        // Only a track whose file is on this device can be played.
        let playable = matches!(track.file, tape_app::FileStatus::Local(_));
        let tag_button_active = self
            .track_tag_menu
            .as_ref()
            .is_some_and(|menu| menu.track_id == track.id);
        let duration = track
            .duration_ms
            .map(format_millis)
            .unwrap_or_else(|| "--:--".to_owned());
        let selected = self.selected_tracks.contains(&track.id);

        div()
            .id(("track-row", index))
            .w_full()
            .h(px(36.))
            .relative()
            .px_3()
            .py_1()
            .when(selected, |row| row.bg(t.ghost_selected))
            .when(!playable, |row| row.text_color(t.text_muted))
            .hover(|style| style.bg(theme().track_bg_hover))
            .border_b_1()
            .border_color(t.border)
            .cursor_pointer()
            .flex()
            .items_center()
            .gap_2()
            .child(self.file_status_icon(("track-file-status", index), track, cx))
            .child(track_artwork(track.artwork_path.clone(), 28.))
            .child(
                div()
                    .flex_grow(1.)
                    .flex_basis(relative(0.38))
                    .truncate()
                    .text_left()
                    .child(track.title.clone()),
            )
            .child(
                div()
                    .flex_grow(1.)
                    .flex_basis(relative(0.28))
                    .truncate()
                    .text_left()
                    .child(track.album.clone().unwrap_or_default()),
            )
            .child(
                div()
                    .flex_grow(1.)
                    .flex_basis(relative(0.24))
                    .truncate()
                    .text_left()
                    .child(track.artist.clone()),
            )
            .child(Self::track_tag_button(
                ("track-tags", index),
                tag_button_active,
                cx.listener(move |this, event: &gpui::ClickEvent, _, cx| {
                    cx.stop_propagation();
                    this.open_track_tag_menu(
                        tag_menu_track_id.clone(),
                        tag_menu_track_title.clone(),
                        event.position(),
                    );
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
            .on_mouse_down(
                gpui::MouseButton::Right,
                Self::track_context_menu_opener(track, cx),
            )
            .on_click(cx.listener(move |this, event: &gpui::ClickEvent, _, cx| {
                let modifiers = event.modifiers();
                if modifiers.secondary() || modifiers.shift {
                    let rows = this.track_data().map_or(&[][..], |data| &data.rows);
                    (this.selected_tracks, this.selection_anchor) = select(
                        rows,
                        &this.selected_tracks,
                        this.selection_anchor,
                        index,
                        modifiers.shift,
                    );
                } else {
                    this.selected_tracks.clear();
                    this.selection_anchor = None;
                    if playable {
                        this.activate_track_from_view(track_id.clone());
                    }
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
                .p_3()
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
            .overflow_hidden()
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

    pub(crate) fn track_tag_button(
        id: impl Into<gpui::ElementId>,
        active: bool,
        on_click: impl Fn(&gpui::ClickEvent, &mut gpui::Window, &mut gpui::App) + 'static,
    ) -> gpui::AnyElement {
        let t = theme();
        div()
            .id(id)
            .w(px(28.))
            .h(px(28.))
            .flex_none()
            .rounded_md()
            .cursor_pointer()
            .flex()
            .items_center()
            .justify_center()
            .bg(if active { t.bg_active } else { t.bg_base })
            .hover(|style| style.bg(theme().bg_muted))
            .child(Self::icon_image(Icon::Tag, 14.))
            .on_click(on_click)
            .into_any_element()
    }

    pub(crate) fn render_track_tag_menu_overlay(&self, cx: &mut Context<Self>) -> gpui::AnyElement {
        let Some(menu) = self.track_tag_menu.clone() else {
            return div().into_any_element();
        };

        let t = theme();
        let selected: std::collections::HashSet<TagId> =
            if self.track_tags.track_id.as_ref() == Some(&menu.track_id) {
                self.track_tags.tag_ids.iter().cloned().collect()
            } else {
                Default::default()
            };
        let tags = self.tags_view.tags.clone();
        let track_id = menu.track_id.clone();
        let left = menu.position.x;
        let top = menu.position.y + px(8.);

        div()
            .id("track-tag-menu-overlay")
            .absolute()
            .top_0()
            .left_0()
            .right_0()
            .bottom_0()
            .child(
                div()
                    .id("track-tag-menu-backdrop")
                    .absolute()
                    .top_0()
                    .left_0()
                    .right_0()
                    .bottom_0()
                    .occlude()
                    .on_mouse_down(
                        gpui::MouseButton::Left,
                        cx.listener(|this, _, _, cx| {
                            this.close_track_tag_menu();
                            cx.notify();
                        }),
                    )
                    .on_mouse_down(
                        gpui::MouseButton::Right,
                        cx.listener(|this, _, _, cx| {
                            this.close_track_tag_menu();
                            cx.notify();
                        }),
                    ),
            )
            .child(
                div()
                    .id("track-tag-menu")
                    .absolute()
                    .left(left)
                    .top(top)
                    .w(px(260.))
                    .max_h(px(340.))
                    .occlude()
                    .overflow_y_scroll()
                    .px_3()
                    .py_3()
                    .bg(t.bg_surface)
                    .border_1()
                    .border_color(t.border_modal)
                    .rounded_lg()
                    .shadow_lg()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .on_click(|_, _, cx| cx.stop_propagation())
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap_2()
                            .child(
                                div()
                                    .truncate()
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .child(menu.track_title),
                            )
                            .child(Self::header_button(
                                "new-tag-from-track-menu",
                                "New",
                                false,
                                cx.listener(move |this, _, _, cx| {
                                    this.open_new_tag_modal(Some(track_id.clone()));
                                    this.close_track_tag_menu();
                                    cx.notify();
                                }),
                            )),
                    )
                    .when(tags.is_empty(), |this| {
                        this.child(
                            div()
                                .text_sm()
                                .text_color(t.text_muted)
                                .child("No tags yet."),
                        )
                    })
                    .children(tags.into_iter().enumerate().map(|(index, tag)| {
                        let tag_id = tag.id.clone();
                        let is_selected = selected.contains(&tag.id);
                        div()
                            .id(("track-tag-menu-row", index))
                            .px_2()
                            .py_2()
                            .rounded_sm()
                            .cursor_pointer()
                            .bg(if is_selected {
                                t.bg_active
                            } else {
                                t.bg_surface
                            })
                            .hover(|style| style.bg(theme().bg_muted))
                            .flex()
                            .items_center()
                            .gap_2()
                            .text_color(if is_selected {
                                t.text_primary
                            } else {
                                t.text_muted
                            })
                            .child(div().w(px(8.)).h(px(8.)).rounded_full().bg(if is_selected {
                                t.accent
                            } else {
                                t.text_faint
                            }))
                            .child(div().truncate().child(tag.name))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.toggle_track_tag_from_menu(tag_id.clone());
                                cx.notify();
                            }))
                    })),
            )
            .into_any_element()
    }
}

/// The selection after a Ctrl/Cmd-click on row `index` (toggles it, and
/// anchors there) or a Shift-click (`extend`: the rows from the anchor to
/// it). Returns the selection and its anchor.
fn select(
    rows: &[TrackRowViewModel],
    selected: &[TrackId],
    anchor: Option<usize>,
    index: usize,
    extend: bool,
) -> (Vec<TrackId>, Option<usize>) {
    let Some(row) = rows.get(index) else {
        return (selected.to_vec(), anchor);
    };
    match anchor.filter(|_| extend) {
        Some(anchor) => {
            let range = anchor.min(index)..=anchor.max(index);
            let ids = rows.get(range).unwrap_or_default();
            (ids.iter().map(|row| row.id.clone()).collect(), Some(anchor))
        }
        None => {
            let mut selected = selected.to_vec();
            match selected.iter().position(|id| *id == row.id) {
                Some(at) => {
                    selected.remove(at);
                }
                None => selected.push(row.id.clone()),
            }
            (selected, Some(index))
        }
    }
}

/// A square artwork thumbnail of `size` pixels, with a note as fallback.
pub(crate) fn track_artwork(path: Option<std::path::PathBuf>, size: f32) -> gpui::AnyElement {
    let t = theme();
    let fallback = move || {
        div()
            .w(px(size))
            .h(px(size))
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
            .w(px(size))
            .h(px(size))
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

#[cfg(test)]
mod tests {
    use super::*;

    fn rows(count: usize) -> Vec<TrackRowViewModel> {
        (0..count)
            .map(|index| TrackRowViewModel {
                id: TrackId(index.to_string()),
                title: String::new(),
                artist: String::new(),
                album: None,
                artwork_path: None,
                duration_ms: None,
                blob: None,
                file: tape_app::FileStatus::Remote,
                reported_on: Vec::new(),
            })
            .collect()
    }

    fn ids(ids: &[&str]) -> Vec<TrackId> {
        ids.iter().map(|id| TrackId((*id).to_owned())).collect()
    }

    #[test]
    fn a_secondary_click_toggles_a_row_and_a_shift_click_selects_a_range() {
        let rows = rows(5);
        let (selected, anchor) = select(&rows, &[], None, 1, false);
        assert_eq!((selected.clone(), anchor), (ids(&["1"]), Some(1)));
        let (selected, anchor) = select(&rows, &selected, anchor, 3, true);
        assert_eq!((selected.clone(), anchor), (ids(&["1", "2", "3"]), Some(1)));
        let (selected, anchor) = select(&rows, &selected, anchor, 2, false);
        assert_eq!((selected, anchor), (ids(&["1", "3"]), Some(2)));
        // Shift without an anchor toggles.
        assert_eq!(select(&rows, &[], None, 4, true), (ids(&["4"]), Some(4)));
    }
}
