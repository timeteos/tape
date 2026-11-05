use gpui::prelude::*;
use gpui::{Context, SharedString, div, px};
use tape_app::{AppCommand, PlaybackState, TrackRowViewModel};

use crate::components::scrollbar::render_scrollbar;
use crate::components::track_list::track_artwork;
use crate::components::uniform_list::uniform_list;
use crate::icons::Icon;
use crate::root::TapeRoot;
use crate::theme::theme;

/// Height of a tracklist row; the list is virtualized with a fixed height.
const ROW_HEIGHT: f32 = 48.;
const ARTWORK_SIZE: f32 = 36.;
/// Left inset of the separator under a row: past the artwork.
const SEPARATOR_INSET: f32 = 58.;

/// What is carried while an upcoming row is dragged: its tape position.
#[derive(Clone)]
pub(crate) struct TracklistDrag {
    position: usize,
    title: SharedString,
}

/// The small card that follows the pointer during a drag.
struct TracklistDragPreview {
    title: SharedString,
}

impl Render for TracklistDragPreview {
    fn render(&mut self, _window: &mut gpui::Window, _cx: &mut Context<Self>) -> impl IntoElement {
        let t = theme();
        div()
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
            .child(self.title.clone())
    }
}

impl TapeRoot {
    pub(crate) fn render_tracklist_panel(&self, cx: &mut Context<Self>) -> gpui::AnyElement {
        let t = theme();
        let total = self.tracklist_view.total_count;
        let row_count = self.tracklist_view.rows.len();
        let count_label = if total == 1 {
            "1 track".to_owned()
        } else {
            format!("{total} tracks")
        };

        let header = div()
            .w_full()
            .h(px(32.))
            .flex_none()
            .px(px(10.))
            .flex()
            .items_center()
            .justify_between()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .child(Self::icon_image_colored(Icon::PanelTracklist, 14., t.icon))
                    .child(
                        div()
                            .text_size(px(13.))
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .text_color(t.text_primary)
                            .child("Tracklist"),
                    )
                    .child(
                        div()
                            .text_size(px(12.))
                            .text_color(t.text_muted)
                            .child(count_label),
                    ),
            )
            .child(Self::ghost_text_button(
                "clear-tracklist",
                "Clear",
                cx.listener(|this, _, _, cx| {
                    this.clear_tracklist();
                    cx.notify();
                }),
            ));

        let body = if row_count == 0 {
            div()
                .flex_1()
                .p_3()
                .flex()
                .items_center()
                .justify_center()
                .text_sm()
                .text_color(t.text_muted)
                .child("The tracklist is empty.")
                .into_any_element()
        } else {
            let entity = cx.entity().clone();
            let notify_id = entity.entity_id();
            let base_handle = self.tracklist_scroll_handle.0.borrow().base_handle.clone();
            div()
                .flex_1()
                .relative()
                .overflow_hidden()
                .child(uniform_list(
                    "tracklist-scroll",
                    row_count,
                    px(ROW_HEIGHT),
                    self.tracklist_scroll_handle.clone(),
                    move |index, _window, cx| {
                        entity.update(cx, |this, cx| {
                            match this.tracklist_view.rows.get(index).cloned() {
                                Some(row) => this.render_tracklist_row(index, &row, cx),
                                None => div().into_any_element(),
                            }
                        })
                    },
                ))
                .child(render_scrollbar(
                    &base_handle,
                    &self.tracklist_scrollbar_drag,
                    notify_id,
                ))
                .into_any_element()
        };

        div()
            .w(t.panel_width)
            .h_full()
            .flex_none()
            .flex_shrink_0()
            .bg(t.bg_panel)
            .border_l_1()
            .border_color(t.border)
            .flex()
            .flex_col()
            .child(header)
            .child(Self::sidebar_divider())
            .child(body)
            .into_any_element()
    }

    fn render_tracklist_row(
        &self,
        index: usize,
        entry: &TrackRowViewModel,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        let t = theme();
        let head = self.tracklist_view.head;
        let is_current = head == Some(index);
        let is_history = head.is_some_and(|head| index < head);
        let is_upcoming = head.is_some_and(|head| index > head);
        let paused = self
            .player_view
            .as_ref()
            .is_some_and(|player| player.state != PlaybackState::Playing);

        let tag_menu_track_id = entry.id.clone();
        let tag_menu_track_title = entry.title.clone();
        let tag_menu_tag_ids = entry.tag_ids.clone();
        let tag_button_active = !entry.tag_ids.is_empty()
            || self
                .track_tag_menu
                .as_ref()
                .is_some_and(|menu| menu.track_id == entry.id);
        let group: SharedString = format!("tracklist-row-{index}").into();
        let title: SharedString = entry.title.clone().into();

        let artwork = div()
            .relative()
            .flex_none()
            .w(px(ARTWORK_SIZE))
            .h(px(ARTWORK_SIZE))
            .rounded_sm()
            .overflow_hidden()
            .when(is_history, |this| this.opacity(0.6))
            .child(track_artwork(entry.artwork_path.clone(), ARTWORK_SIZE))
            .when(is_current, |this| {
                this.child(
                    div()
                        .absolute()
                        .top_0()
                        .left_0()
                        .size_full()
                        .flex()
                        .items_center()
                        .justify_center()
                        .bg(t.bg_overlay)
                        .child(Self::icon_image_colored(
                            if paused {
                                Icon::PlayerPause
                            } else {
                                Icon::AudioOn
                            },
                            14.,
                            t.accent,
                        )),
                )
            });

        let tag_button = div()
            .flex_none()
            .when(!tag_button_active, |this| {
                this.invisible()
                    .group_hover(group.clone(), |style| style.visible())
            })
            .child(Self::track_tag_button(
                ("tracklist-entry-tags", index),
                tag_button_active,
                cx.listener(move |this, event: &gpui::ClickEvent, _, cx| {
                    cx.stop_propagation();
                    this.open_track_tag_menu(
                        tag_menu_track_id.clone(),
                        tag_menu_track_title.clone(),
                        tag_menu_tag_ids.clone(),
                        event.position(),
                    );
                    cx.notify();
                }),
            ));

        div()
            .id(("tracklist-entry", index))
            .group(group)
            .relative()
            .w_full()
            .h(px(ROW_HEIGHT))
            .flex_none()
            .px(px(10.))
            .gap(px(10.))
            .flex()
            .items_center()
            .border_1()
            .border_color(gpui::transparent_black())
            .cursor_pointer()
            .when(is_current, |this| this.bg(t.ghost_selected))
            .when(!is_current, |this| {
                this.hover(|style| style.bg(theme().ghost_hover))
            })
            .child(artwork)
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .truncate()
                            .text_sm()
                            .text_color(if is_history {
                                t.text_muted
                            } else {
                                t.text_primary
                            })
                            .when(is_current, |this| {
                                this.font_weight(gpui::FontWeight::SEMIBOLD)
                            })
                            .child(entry.title.clone()),
                    )
                    .child(
                        div()
                            .truncate()
                            .text_size(px(12.))
                            .text_color(t.text_muted)
                            .child(entry.artist.clone()),
                    ),
            )
            .child(tag_button)
            .when(!is_current, |this| {
                this.child(
                    div()
                        .absolute()
                        .bottom_0()
                        .left(px(SEPARATOR_INSET))
                        .right_0()
                        .h(px(1.))
                        .bg(t.divider),
                )
            })
            .when(is_current, |this| {
                this.child(
                    div()
                        .absolute()
                        .top_0()
                        .bottom_0()
                        .left_0()
                        .w(px(3.))
                        .bg(t.accent),
                )
            })
            .when(is_upcoming, |this| {
                let drag = TracklistDrag {
                    position: index,
                    title: title.clone(),
                };
                this.on_drag(drag, |drag, _offset, _window, cx| {
                    let title = drag.title.clone();
                    cx.new(|_| TracklistDragPreview { title })
                })
                .drag_over::<TracklistDrag>(|style, _, _, _| {
                    let t = theme();
                    style.bg(t.ghost_selected).border_color(t.accent)
                })
                .on_drop(cx.listener(
                    move |this, dragged: &TracklistDrag, _, cx| {
                        if dragged.position != index {
                            this.dispatch(AppCommand::SwapTracklistEntries(
                                dragged.position,
                                index,
                            ));
                        }
                        cx.notify();
                    },
                ))
            })
            .on_click(cx.listener(move |this, _, _, cx| {
                this.dispatch(AppCommand::ActivateTracklistEntry(index));
                cx.notify();
            }))
            .into_any_element()
    }
}
