use std::rc::Rc;

use gpui::prelude::*;
use gpui::{
    Anchor, App, ClickEvent, Context, MouseButton, MouseDownEvent, Pixels, Point, SharedString,
    Window, anchored, div, px,
};
use tape_app::{AppCommand, TrackAvailability, TrackRowViewModel};

use crate::root::{TapeRoot, TrackContextMenuContext};
use crate::theme::theme;

type Handler = Box<dyn Fn(&ClickEvent, &mut Window, &mut App)>;

/// One line of a context menu.
pub(crate) enum Entry {
    Item {
        label: SharedString,
        /// A disabled item is muted and does nothing.
        enabled: bool,
        handler: Handler,
    },
    Separator,
}

impl Entry {
    pub(crate) fn item(
        label: impl Into<SharedString>,
        enabled: bool,
        handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        Self::Item {
            label: label.into(),
            enabled,
            handler: Box::new(handler),
        }
    }
}

/// A Zed-style context menu at `position`, kept inside the window. It sits
/// on a full-window backdrop that swallows clicks; a click on it calls
/// `on_dismiss`.
pub(crate) fn render_context_menu(
    id: &'static str,
    position: Point<Pixels>,
    entries: Vec<Entry>,
    on_dismiss: impl Fn(&MouseDownEvent, &mut Window, &mut App) + 'static,
) -> gpui::AnyElement {
    let t = theme();
    let on_dismiss = Rc::new(on_dismiss);
    let dismiss_left = on_dismiss.clone();
    let dismiss_right = on_dismiss;

    let menu = div()
        .id(id)
        .min_w(px(180.))
        .p(px(4.))
        .occlude()
        .bg(t.bg_surface)
        .border_1()
        .border_color(t.border_modal)
        .rounded_lg()
        .shadow_lg()
        .flex()
        .flex_col()
        .children(entries.into_iter().enumerate().map(|(index, entry)| {
            match entry {
                Entry::Separator => div()
                    .my_1()
                    .h(px(1.))
                    .w_full()
                    .bg(t.divider)
                    .into_any_element(),
                Entry::Item {
                    label,
                    enabled,
                    handler,
                } => div()
                    .id((id, index))
                    .h(px(24.))
                    .px(px(6.))
                    .rounded_sm()
                    .flex()
                    .items_center()
                    .text_size(px(13.))
                    .child(label)
                    .when(enabled, |this| {
                        this.cursor_pointer()
                            .text_color(t.text_primary)
                            .hover(|style| style.bg(theme().ghost_hover))
                            .active(|style| style.bg(theme().ghost_selected))
                            .on_click(move |event, window, cx| {
                                cx.stop_propagation();
                                handler(event, window, cx);
                            })
                    })
                    .when(!enabled, |this| this.text_color(t.text_muted))
                    .into_any_element(),
            }
        }));

    div()
        .absolute()
        .top_0()
        .left_0()
        .right_0()
        .bottom_0()
        .child(
            div()
                .absolute()
                .top_0()
                .left_0()
                .right_0()
                .bottom_0()
                .occlude()
                .on_mouse_down(MouseButton::Left, move |event, window, cx| {
                    dismiss_left(event, window, cx)
                })
                .on_mouse_down(MouseButton::Right, move |event, window, cx| {
                    dismiss_right(event, window, cx)
                }),
        )
        .child(
            anchored()
                .position(position)
                .anchor(Anchor::TopLeft)
                .snap_to_window_with_margin(px(8.))
                .child(menu),
        )
        .into_any_element()
}

impl TapeRoot {
    /// The right-click handler of a track row: opens the track's menu at the
    /// pointer.
    pub(crate) fn track_context_menu_opener(
        track: &TrackRowViewModel,
        cx: &mut Context<Self>,
    ) -> impl Fn(&MouseDownEvent, &mut Window, &mut App) + 'static {
        let track_id = track.id.clone();
        let track_title = track.title.clone();
        let tag_ids = track.tag_ids.clone();
        // Only a track whose file is on this device can be played or queued.
        let playable = matches!(track.availability, TrackAvailability::Local(_));
        cx.listener(move |this, event: &MouseDownEvent, _, cx| {
            this.track_tag_menu = None;
            this.track_context_menu = Some(TrackContextMenuContext {
                track_id: track_id.clone(),
                track_title: track_title.clone(),
                tag_ids: tag_ids.clone(),
                playable,
                position: event.position,
            });
            cx.stop_propagation();
            cx.notify();
        })
    }

    pub(crate) fn render_track_context_menu_overlay(
        &self,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        let Some(menu) = self.track_context_menu.clone() else {
            return div().into_any_element();
        };
        let playable = menu.playable;

        let play = {
            let track_id = menu.track_id.clone();
            cx.listener(move |this, _: &ClickEvent, _, cx| {
                this.track_context_menu = None;
                this.activate_track_from_view(track_id.clone());
                cx.notify();
            })
        };
        let play_next = {
            let track_id = menu.track_id.clone();
            cx.listener(move |this, _: &ClickEvent, _, cx| {
                this.track_context_menu = None;
                this.dispatch(AppCommand::PlayNext(track_id.clone()));
                cx.notify();
            })
        };
        let add_to_queue = {
            let track_id = menu.track_id.clone();
            cx.listener(move |this, _: &ClickEvent, _, cx| {
                this.track_context_menu = None;
                this.dispatch(AppCommand::AddToQueue(track_id.clone()));
                cx.notify();
            })
        };
        let tags = {
            let menu = menu.clone();
            cx.listener(move |this, _: &ClickEvent, _, cx| {
                this.track_context_menu = None;
                this.open_track_tag_menu(
                    menu.track_id.clone(),
                    menu.track_title.clone(),
                    menu.tag_ids.clone(),
                    menu.position,
                );
                cx.notify();
            })
        };

        render_context_menu(
            "track-context-menu",
            menu.position,
            vec![
                Entry::item("Play", playable, play),
                Entry::item("Play next", playable, play_next),
                Entry::item("Add to queue", playable, add_to_queue),
                Entry::Separator,
                Entry::item("Tags…", true, tags),
            ],
            cx.listener(|this, _: &MouseDownEvent, _, cx| {
                this.track_context_menu = None;
                cx.notify();
            }),
        )
    }
}
