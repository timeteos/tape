use std::ops::Range;

use gpui::prelude::*;
use gpui::{Context, ObjectFit, SharedString, div, img, px, relative};
use tape_app::{
    AppCommand, CatalogCommand, CatalogViewModel, MAX_TRACK_ROWS, TagCommand, TrackRowViewModel,
    TrackSortAttribute, TracksViewModel,
};
use tape_core::{Placement, TagId, TrackId};

use crate::components::scrollbar::render_scrollbar;
use crate::components::uniform_list::uniform_list;
use crate::helpers::format_millis;
use crate::icons::Icon;
use crate::root::TapeRoot;
use crate::theme::theme;

/// What is carried while rows of a tag's listing are dragged: the tracks that
/// move, in list order, and the row the drag started on.
#[derive(Clone)]
struct DraggedTracks {
    from: usize,
    tracks: Vec<TrackId>,
    label: SharedString,
}

/// The small card that follows the pointer during a drag.
struct DraggedTracksPreview {
    label: SharedString,
}

impl Render for DraggedTracksPreview {
    fn render(&mut self, _window: &mut gpui::Window, _cx: &mut Context<Self>) -> impl IntoElement {
        let t = theme();
        div()
            // A drag is laid out outside the window's root element.
            .font_family(crate::assets::FONT_FAMILY)
            .max_w(px(240.))
            .px(px(10.))
            .py(px(6.))
            .rounded_md()
            .bg(t.bg_panel)
            .border_1()
            .border_color(t.border_modal)
            .shadow_md()
            .truncate()
            .text_sm()
            .text_color(t.text_primary)
            .child(self.label.clone())
    }
}

impl TapeRoot {
    fn track_data(&self) -> Option<&TracksViewModel> {
        match &self.catalog_view {
            CatalogViewModel::Tracks(data) => Some(data),
            _ => None,
        }
    }

    /// The tag whose order the rows can be dragged to change: the one tag
    /// selected, when its tracks are listed in its order.
    fn reorderable_tag(&self) -> Option<&TagId> {
        let [tag] = self.tags_view.selected_tags.as_deref()? else {
            return None;
        };
        let data = self.track_data()?;
        (data.sort[0] == TrackSortAttribute::TagOrder).then_some(tag)
    }

    /// The tracks a drag of row `index` (`track`) moves: the whole selection
    /// if it is part of it, rows not loaded included, otherwise only it. The
    /// catalog keeps their order.
    fn dragged_tracks(&self, index: usize, track: &TrackRowViewModel) -> DraggedTracks {
        let tracks = if self.selected_tracks.contains(&track.id) {
            self.selected_tracks.clone()
        } else {
            vec![track.id.clone()]
        };
        let label = match tracks.len() {
            1 => track.title.clone().into(),
            count => format!("{count} tracks").into(),
        };
        DraggedTracks {
            from: index,
            tracks,
            label,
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
        let dragged = self
            .reorderable_tag()
            .map(|_| self.dragged_tracks(index, track));
        let drop_track_id = track.id.clone();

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
            .when_some(dragged, |row, dragged| {
                let over_id = drop_track_id.clone();
                row.on_drag(dragged, |dragged, _, _, cx| {
                    let label = dragged.label.clone();
                    cx.new(|_| DraggedTracksPreview { label })
                })
                // A line where the tracks would land: above the row when they
                // come from below it, under it otherwise.
                .drag_over::<DraggedTracks>(move |style, dragged, _, _| {
                    let accent = theme().accent;
                    if dragged.tracks.contains(&over_id) {
                        style
                    } else if index > dragged.from {
                        style.border_b_2().border_color(accent)
                    } else {
                        style.border_t_2().border_b_0().border_color(accent)
                    }
                })
                .on_drop(cx.listener(
                    move |this, dragged: &DraggedTracks, _, _| {
                        if dragged.tracks.contains(&drop_track_id) {
                            return;
                        }
                        let Some(tag_id) = this.reorderable_tag().cloned() else {
                            return;
                        };
                        let placement = if index > dragged.from {
                            Placement::After(drop_track_id.clone())
                        } else {
                            Placement::Before(drop_track_id.clone())
                        };
                        this.dispatch(AppCommand::Tags(TagCommand::MoveTracks {
                            tag_id,
                            track_ids: dragged.tracks.clone(),
                            placement,
                        }));
                    },
                ))
            })
            .on_click(cx.listener(move |this, event: &gpui::ClickEvent, _, cx| {
                let modifiers = event.modifiers();
                if modifiers.secondary() || modifiers.shift {
                    let (first, rows) = this
                        .track_data()
                        .map_or((0, &[][..]), |data| (data.visible_range.start, &data.rows));
                    (this.selected_tracks, this.selection_anchor) = select(
                        rows,
                        first,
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

        if track_data.total_count == 0 {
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
        let loaded_from = track_data.visible_range.start;
        let row_count = track_data.total_count;
        let entity = cx.entity().clone();
        let window_entity = entity.clone();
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
                    .child(
                        uniform_list(
                            "track-scroll",
                            row_count,
                            px(36.),
                            self.track_scroll_handle.clone(),
                            move |index, _window, cx| {
                                entity.update(cx, |this, cx| {
                                    match index.checked_sub(loaded_from).and_then(|at| rows.get(at))
                                    {
                                        Some(track) => this.render_track_row(index, track, cx),
                                        None => track_placeholder(index),
                                    }
                                })
                            },
                        )
                        .on_visible_range(move |visible, _window, cx| {
                            window_entity.update(cx, |this, _| this.request_track_rows(visible));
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

/// The rows of the listing to ask for, when the `visible` ones are not all in
/// the `loaded` window: a window with most of its rows in the direction the
/// list moves, not past the `total` rows. Past the end of the loaded window,
/// it starts a quarter of its size before the first visible row; before its
/// start, it ends a quarter of its size after the last one. `None` when the
/// visible rows are loaded, or are in the window `requested` already: while
/// it loads, the rows move on screen, and asking for a window that follows
/// them on each frame would make the app drop each answer for the next
/// request.
fn window_to_request(
    visible: &Range<usize>,
    loaded: &Range<usize>,
    total: usize,
    requested: Option<&Range<usize>>,
) -> Option<Range<usize>> {
    let covers = |window: &Range<usize>| window.start <= visible.start && visible.end <= window.end;
    if visible.is_empty() || covers(loaded) || requested.is_some_and(covers) {
        return None;
    }
    let start = if visible.start < loaded.start {
        (visible.end + MAX_TRACK_ROWS / 4).saturating_sub(MAX_TRACK_ROWS)
    } else {
        visible.start.saturating_sub(MAX_TRACK_ROWS / 4)
    }
    .min(total.saturating_sub(MAX_TRACK_ROWS));
    Some(start..start + MAX_TRACK_ROWS)
}

impl TapeRoot {
    /// The track list shows these rows: ask for others if they are not loaded.
    fn request_track_rows(&mut self, visible: Range<usize>) {
        let Some(data) = self.track_data() else {
            return;
        };
        let window = window_to_request(
            &visible,
            &data.visible_range,
            data.total_count,
            self.requested_track_rows.as_ref(),
        );
        if let Some(window) = window {
            log::info!("asking for track rows {window:?} (rows {visible:?} on screen)");
            // Recorded once sent: a window that was not sent is asked again.
            if self.dispatch(AppCommand::Catalog(CatalogCommand::SetTrackRange(
                window.clone(),
            ))) {
                self.requested_track_rows = Some(window);
            }
        }
    }
}

/// A row whose track is not loaded yet.
fn track_placeholder(index: usize) -> gpui::AnyElement {
    div()
        .id(("track-row", index))
        .w_full()
        .h(px(36.))
        .border_b_1()
        .border_color(theme().border)
        .into_any_element()
}

/// The selection after a Ctrl/Cmd-click on row `index` (toggles it, and
/// anchors there) or a Shift-click (`extend`: the rows from the anchor to
/// it). Rows are indices into the whole listing; `rows` are those loaded,
/// from index `first`. A Shift-click range covering rows that are not loaded
/// selects only the loaded rows of it. Returns the selection and its anchor.
fn select(
    rows: &[TrackRowViewModel],
    first: usize,
    selected: &[TrackId],
    anchor: Option<usize>,
    index: usize,
    extend: bool,
) -> (Vec<TrackId>, Option<usize>) {
    let Some(row) = index.checked_sub(first).and_then(|at| rows.get(at)) else {
        return (selected.to_vec(), anchor);
    };
    match anchor.filter(|_| extend) {
        Some(anchor) => {
            let from = anchor.min(index).max(first);
            let to = (anchor.max(index) + 1).min(first + rows.len());
            let ids = rows
                .get(from - first..to.saturating_sub(first))
                .unwrap_or_default();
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
mod tests;
