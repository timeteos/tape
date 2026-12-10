//! One pointer dispatcher for the list. GPUI still owns the native drag
//! threshold and drag/drop dispatch, so other surfaces can take the same drop.

use std::{
    cell::{Cell, RefCell},
    rc::Rc,
    time::Duration,
};

use gpui::prelude::*;
use gpui::{
    AnyTooltip, App, Bounds, DispatchPhase, Entity, EntityId, Hitbox, MouseButton, MouseDownEvent,
    MouseMoveEvent, MouseUpEvent, Pixels, Point, Task, Window, px,
};
use tape_app::{AppCommand, ExportScope, FileStatus as TrackFile, TagCommand};
use tape_core::{Placement, TrackId};

use super::{RowHit, TrackListFrame};
use crate::{
    components::{
        drag::{DragPreview, DraggedTracks, TrackDrag},
        file_status::{FileStatus, file_status},
        uniform_list::UniformList,
    },
    root::{TagTarget, TapeRoot},
};

const TOOLTIP_DELAY: Duration = Duration::from_millis(500);

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum SubZone {
    Body,
    File,
    Tags,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) struct Hover {
    pub(super) row: usize,
    pub(super) cell: Option<usize>,
    pub(super) zone: SubZone,
}

struct Press {
    index: usize,
    id: TrackId,
    title: String,
    zone: SubZone,
    offset: Point<Pixels>,
}

struct StatusTooltip {
    id: TrackId,
    ready: Rc<Cell<bool>>,
    position: Point<Pixels>,
    _timer: Task<()>,
}

/// The press and tooltip timer stay alive when the catalog is invalidated.
#[derive(Default)]
pub(crate) struct TrackListInput {
    press: RefCell<Option<Press>>,
    tooltip: RefCell<Option<StatusTooltip>>,
}

impl TrackListInput {
    pub(crate) fn clear(&self) {
        self.press.take();
        self.tooltip.take();
    }

    pub(super) fn prepaint_tooltip(
        &self,
        id: &TrackId,
        bounds: Bounds<Pixels>,
        hitbox: Hitbox,
        status: &FileStatus,
        window: &mut Window,
        cx: &mut App,
    ) {
        let position = window.mouse_position();
        if !bounds.contains(&position)
            || window.last_input_was_touch()
            || window.last_input_was_keyboard()
        {
            return;
        }
        let tooltip = self.tooltip.borrow();
        if let Some(tooltip) = tooltip
            .as_ref()
            .filter(|tooltip| &tooltip.id == id && tooltip.ready.get())
        {
            let view = status.tooltip(window, cx);
            window.set_tooltip(AnyTooltip {
                view,
                mouse_position: tooltip.position,
                check_visible_and_update: Rc::new(move |_, window, cx| {
                    !cx.has_active_drag()
                        && hitbox.is_hovered(window)
                        && bounds.contains(&window.mouse_position())
                }),
            });
        }
    }

    fn update_tooltip(&self, id: Option<&TrackId>, notify: EntityId, window: &Window, cx: &App) {
        let mut tooltip = self.tooltip.borrow_mut();
        if tooltip.as_ref().map(|tooltip| &tooltip.id) == id {
            return;
        }
        *tooltip = id.map(|id| {
            let ready = Rc::new(Cell::new(false));
            let set_ready = ready.clone();
            let timer = window.spawn(cx, async move |cx| {
                cx.background_executor().timer(TOOLTIP_DELAY).await;
                set_ready.set(true);
                cx.update(move |_, cx| cx.notify(notify)).ok();
            });
            StatusTooltip {
                id: id.clone(),
                ready,
                position: window.mouse_position(),
                _timer: timer,
            }
        });
    }
}

impl TrackListFrame {
    fn with_hit<R>(&self, window: &Window, f: impl FnOnce(&RowHit) -> R) -> Option<R> {
        let hits = self.hits.borrow();
        let first = hits.first()?;
        let y = window.mouse_position().y - first.hitbox.top();
        if y < px(0.) {
            return None;
        }
        let offset = (y / self.height).floor() as usize;
        let hit = hits.get(offset)?;
        hit.hitbox.is_hovered(window).then(|| f(hit))
    }

    fn hover(&self, window: &Window, cx: &App) -> Option<Hover> {
        if cx.has_active_drag() || window.last_input_was_touch() {
            return None;
        }
        self.with_hit(window, |hit| hit.hover(window.mouse_position()))
    }

    fn landing(&self, dragged: &TrackDrag, window: &Window) -> Option<(usize, bool)> {
        let from = dragged.from?;
        let index = self.with_hit(window, |hit| hit.index)?;
        let track = self.track(index)?;
        (!dragged.tracks.contains(&track.id)).then_some((index, index > from))
    }

    pub(crate) fn configure_list(
        self: &Rc<Self>,
        list: UniformList,
        reorderable: bool,
        root: Entity<TapeRoot>,
    ) -> UniformList {
        let frame = self.clone();
        let drag_root = root.clone();
        let external_root = root.clone();
        let input = self.input.clone();
        let drop_root = root.clone();
        let list = list
            .on_drag(DraggedTracks::default(), move |dragged, _, _, cx| {
                let Some(press) = input.press.borrow_mut().take() else {
                    return DragPreview::new(&"".into(), cx);
                };
                let drag =
                    drag_root
                        .read(cx)
                        .dragged_tracks(press.index, &press.id, &press.title, false);
                dragged.start_at(drag, press.offset, cx)
            })
            .external_drag_payload(move |dragged: &DraggedTracks, _, cx| {
                let tracks = dragged.get()?.tracks.clone();
                external_root.update(cx, |root, cx| {
                    root.stage_external_drag(ExportScope::Tracks(tracks), cx)
                })
            })
            .on_frame_paint(move |hitbox, window, cx| {
                frame.paint_input(hitbox, root, window, cx);
            });

        if reorderable {
            let frame = self.clone();
            let drop_frame = self.clone();
            list.drag_over::<DraggedTracks>(move |style, dragged, window, _| {
                frame
                    .landing
                    .set(dragged.get().and_then(|drag| frame.landing(drag, window)));
                style
            })
            .on_drop(move |dragged: &DraggedTracks, window, cx| {
                let Some(dragged) = dragged.get() else { return };
                let Some((index, after)) = drop_frame.landing(dragged, window) else {
                    return;
                };
                let Some(target) = drop_frame.track(index) else {
                    return;
                };
                drop_root.update(cx, |root, _| {
                    let Some(tag_id) = root.reorderable_tag().cloned() else {
                        return;
                    };
                    let placement = if after {
                        Placement::After(target.id.clone())
                    } else {
                        Placement::Before(target.id.clone())
                    };
                    root.dispatch(AppCommand::Tags(TagCommand::MoveTracks {
                        tag_id,
                        track_ids: dragged.tracks.clone(),
                        placement,
                    }));
                });
            })
        } else {
            list
        }
    }

    fn paint_input(
        self: &Rc<Self>,
        list_hitbox: &Hitbox,
        root: Entity<TapeRoot>,
        window: &mut Window,
        cx: &mut App,
    ) {
        let mut hover = self.hover(window, cx);
        let tooltip_id = hover
            .filter(|hover| hover.zone == SubZone::File && self.input.press.borrow().is_none())
            .and_then(|hover| self.track(hover.row))
            .map(|track| &track.id);
        self.input
            .update_tooltip(tooltip_id, self.notify, window, cx);

        let frame = self.clone();
        window.on_mouse_event(move |_: &MouseMoveEvent, phase, window, cx| {
            if phase != DispatchPhase::Capture || cx.has_active_drag() {
                return;
            }
            let next = frame.hover(window, cx);
            if next != hover {
                hover = next;
                frame.input.tooltip.take();
                cx.notify(frame.notify);
            }
        });

        let list = list_hitbox.clone();
        let frame = self.clone();
        let down_root = root.clone();
        window.on_mouse_event(move |event: &MouseDownEvent, phase, window, cx| {
            if phase == DispatchPhase::Capture {
                if frame.input.tooltip.take().is_some() {
                    cx.notify(frame.notify);
                }
                return;
            }
            if event.button == MouseButton::Left {
                frame.input.press.take();
            }
            let over = frame.with_hit(window, |hit| {
                (hit.index, hit.click_zone(event.position), hit.hitbox.origin)
            });
            let Some((index, zone, origin)) = over else {
                // Keep GPUI's list-level drag source from arming on empty
                // space, including unloaded rows and the rail gutters.
                if event.button == MouseButton::Left && list.is_hovered(window) {
                    cx.stop_propagation();
                }
                return;
            };
            let Some(track) = frame.track(index) else {
                return;
            };
            match event.button {
                MouseButton::Left => {
                    frame.input.press.replace(Some(Press {
                        index,
                        id: track.id.clone(),
                        title: track.title.clone(),
                        zone,
                        offset: origin - list.origin,
                    }));
                    // A control receives a click without arming row dragging.
                    if zone != SubZone::Body {
                        cx.stop_propagation();
                    }
                }
                MouseButton::Right => down_root.update(cx, |root, cx| {
                    root.open_track_context_menu(track, event, window, cx);
                }),
                _ => {}
            }
        });

        let frame = self.clone();
        let mut press = None;
        window.on_mouse_event(move |event: &MouseUpEvent, phase, window, cx| {
            if event.button != MouseButton::Left {
                return;
            }
            if phase == DispatchPhase::Capture {
                press = frame.input.press.take();
                return;
            }
            let Some(press) = press.take().filter(|_| !cx.has_active_drag()) else {
                return;
            };
            let target = frame.with_hit(window, |hit| (hit.index, hit.click_zone(event.position)));
            let Some(track) = frame
                .track(press.index)
                .filter(|track| track.id == press.id)
            else {
                return;
            };
            if target != Some((press.index, press.zone)) {
                cx.notify(frame.notify);
                return;
            }
            root.update(cx, |root, cx| match press.zone {
                SubZone::File => {
                    let status =
                        file_status(track, &root.library_info_view.devices, &root.downloads_view);
                    root.track_file_clicked(&status, &track.id, &track.title, window, cx);
                    cx.stop_propagation();
                }
                SubZone::Tags => {
                    root.open_tag_picker(
                        TagTarget::Track(track.id.clone()),
                        event.position,
                        window,
                        cx,
                    );
                    cx.stop_propagation();
                }
                SubZone::Body => root.track_clicked(
                    press.index,
                    &track.id,
                    matches!(track.file, TrackFile::Local(_)),
                    event.modifiers,
                    None,
                    cx,
                ),
            });
        });
    }
}
