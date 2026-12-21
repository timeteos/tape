//! One pointer dispatcher for the list. GPUI still owns the native drag
//! threshold and drag/drop dispatch, so other surfaces can take the same drop.

use std::{
    cell::{Cell, RefCell},
    collections::HashMap,
    ops::Range,
    rc::Rc,
    sync::Arc,
    time::{Duration, Instant},
};

use gpui::prelude::*;
use gpui::{
    AnyTooltip, App, Bounds, DispatchPhase, Entity, EntityId, Hitbox, LineLayout, MouseButton,
    MouseDownEvent, MouseMoveEvent, MouseUpEvent, Pixels, Point, Resource, Task, Window, px,
};
use tape_app::{AppCommand, Artwork, ExportScope, TagCommand, TrackRowViewModel};
use tape_core::{BlobId, Placement, TrackId};

use super::{RowHit, TrackListFrame};
use crate::{
    components::{
        drag::{DragPreview, DraggedTracks, TrackDrag},
        file_status::{FileStatus, file_status},
        progress::COMPLETION_DURATION,
        sort_header::TEXT_COLUMNS,
        ui::CoverResourceCache,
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

pub(super) struct CachedTrackRow {
    pub(super) col_mask: u16,
    pub(super) title: String,
    pub(super) album: Option<String>,
    pub(super) artist: String,
    pub(super) year: Option<u32>,
    pub(super) track_number: Option<u32>,
    pub(super) listen_count: u64,
    pub(super) rating: Option<u16>,
    pub(super) size_bytes: Option<u64>,
    pub(super) duration_ms: Option<u64>,
    pub(super) lines: [Option<Arc<LineLayout>>; TEXT_COLUMNS],
    pub(super) last_used: u64,
}

impl CachedTrackRow {
    fn matches(&self, track: &TrackRowViewModel, col_mask: u16) -> bool {
        self.col_mask == col_mask
            && self.year == track.year
            && self.track_number == track.track_number
            && self.listen_count == track.listen_count
            && self.rating == track.rating
            && self.size_bytes == track.size_bytes
            && self.duration_ms == track.duration_ms
            && self.title == track.title
            && self.artist == track.artist
            && self.album == track.album
    }
}

#[derive(Default)]
pub(super) struct TrackRowCache {
    style_key: (u32, u32, u32),
    frame: u64,
    rows: HashMap<TrackId, CachedTrackRow>,
    covers: CoverResourceCache,
    sans_text: HashMap<String, Arc<LineLayout>>,
    mono_text: HashMap<String, Arc<LineLayout>>,
}

impl TrackRowCache {
    const MAX_CACHED_ROWS: usize = 2048;

    pub(super) fn prepare(&mut self, style_key: (u32, u32, u32)) {
        self.frame = self.frame.wrapping_add(1);
        if self.style_key != style_key {
            self.style_key = style_key;
            self.rows.clear();
            self.sans_text.clear();
            self.mono_text.clear();
            return;
        }
        if self.rows.len() > Self::MAX_CACHED_ROWS {
            let cutoff = self.frame.saturating_sub(64);
            self.rows.retain(|_, row| row.last_used >= cutoff);
            if self.rows.len() > Self::MAX_CACHED_ROWS {
                let tight = self.frame.saturating_sub(2);
                self.rows.retain(|_, row| row.last_used >= tight);
            }
        }
        if self.sans_text.len() > 4096 {
            self.sans_text.clear();
        }
        if self.mono_text.len() > 2048 {
            self.mono_text.clear();
        }
    }

    pub(super) fn get(
        &mut self,
        track: &TrackRowViewModel,
        col_mask: u16,
    ) -> Option<[Option<Arc<LineLayout>>; TEXT_COLUMNS]> {
        let row = self.rows.get_mut(&track.id)?;
        if !row.matches(track, col_mask) {
            return None;
        }
        row.last_used = self.frame;
        Some(row.lines.clone())
    }

    pub(super) fn resolve_cover(
        &mut self,
        artwork: Option<&Artwork>,
        size: f32,
        window: &Window,
    ) -> Option<Resource> {
        self.covers.resolve_for_window(artwork, size, window)
    }

    pub(super) fn shape_shared(
        &mut self,
        mono: bool,
        text: &str,
        style: &gpui::TextStyle,
        window: &Window,
    ) -> Arc<LineLayout> {
        let map = if mono {
            &mut self.mono_text
        } else {
            &mut self.sans_text
        };
        if let Some(line) = map.get(text) {
            return line.clone();
        }
        let line = super::shape(text, style, window);
        map.insert(text.to_owned(), line.clone());
        line
    }

    pub(super) fn insert(&mut self, id: TrackId, mut row: CachedTrackRow) {
        row.last_used = self.frame;
        self.rows.insert(id, row);
    }
}

#[derive(Clone, Copy)]
enum SeenDownload {
    Downloading(BlobId),
    Completing { blob: BlobId, started: Instant },
}

/// The press, tooltip timer, download-completion state, and cross-frame shaped
/// row cache stay alive while the catalog scrolls.
#[derive(Default)]
pub(crate) struct TrackListInput {
    press: RefCell<Option<Press>>,
    tooltip: RefCell<Option<StatusTooltip>>,
    /// Tracks visible rows currently downloading or playing the completion
    /// animation. Pruned to the current visible range each frame so scrolling a
    /// row out of view and back in never restarts a finished animation.
    seen_downloads: RefCell<HashMap<usize, SeenDownload>>,
    pub(super) row_cache: RefCell<TrackRowCache>,
}

impl TrackListInput {
    pub(crate) fn clear(&self) {
        self.press.take();
        self.tooltip.take();
        self.seen_downloads.borrow_mut().clear();
    }

    /// Whether row `index` transitioned from downloading to local while visible
    /// and is still within its completion animation window.
    pub(super) fn check_completing(
        &self,
        index: usize,
        blob: Option<BlobId>,
        local: bool,
        downloading: bool,
        now: Instant,
    ) -> bool {
        if !downloading && self.seen_downloads.borrow().is_empty() {
            return false;
        }
        let mut seen = self.seen_downloads.borrow_mut();
        let Some(blob) = blob else {
            seen.remove(&index);
            return false;
        };
        if downloading {
            seen.insert(index, SeenDownload::Downloading(blob));
            return false;
        }
        if local {
            match seen.get(&index).copied() {
                Some(SeenDownload::Downloading(prev_blob)) if prev_blob == blob => {
                    seen.insert(index, SeenDownload::Completing { blob, started: now });
                    return true;
                }
                Some(SeenDownload::Completing {
                    blob: prev_blob,
                    started,
                }) if prev_blob == blob => {
                    if now.saturating_duration_since(started) < COMPLETION_DURATION {
                        return true;
                    }
                    seen.remove(&index);
                    return false;
                }
                _ => {}
            }
        }
        seen.remove(&index);
        false
    }

    /// Drop download-completion state for rows that are no longer visible on
    /// screen, matching `RowIndicator`'s keyed-state lifetime.
    pub(super) fn prune_seen_downloads(&self, visible: Range<usize>) {
        if self.seen_downloads.borrow().is_empty() {
            return;
        }
        self.seen_downloads
            .borrow_mut()
            .retain(|index, _| visible.contains(index));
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
                    if root.remote.device.is_some() {
                        return;
                    }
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
                    root.track_playable(track),
                    event.modifiers,
                    None,
                    cx,
                ),
            });
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn blob(byte: u8) -> BlobId {
        BlobId([byte; 32])
    }

    #[test]
    fn completion_plays_once_and_expires_after_duration() {
        let input = TrackListInput::default();
        let t0 = Instant::now();
        let b = Some(blob(1));

        assert!(!input.check_completing(5, b, false, true, t0));
        assert!(input.check_completing(5, b, true, false, t0));
        assert!(input.check_completing(
            5,
            b,
            true,
            false,
            t0 + COMPLETION_DURATION - Duration::from_millis(1)
        ));
        assert!(!input.check_completing(5, b, true, false, t0 + COMPLETION_DURATION));
        // Subsequent frames stay resting.
        assert!(!input.check_completing(5, b, true, false, t0 + COMPLETION_DURATION * 2));
    }

    #[test]
    fn completion_does_not_restart_when_row_leaves_and_reenters_view() {
        let input = TrackListInput::default();
        let t0 = Instant::now();
        let b = Some(blob(2));

        // Download finishes while visible: starts completing.
        assert!(!input.check_completing(5, b, false, true, t0));
        assert!(input.check_completing(5, b, true, false, t0));

        // Row scrolls out of view.
        input.prune_seen_downloads(20..40);

        // Row scrolls back into view: must not restart completion animation.
        assert!(!input.check_completing(5, b, true, false, t0 + Duration::from_millis(100)));
    }

    #[test]
    fn download_finished_while_offscreen_does_not_animate_on_reentry() {
        let input = TrackListInput::default();
        let t0 = Instant::now();
        let b = Some(blob(3));

        // Row seen downloading, then scrolled out of view.
        assert!(!input.check_completing(5, b, false, true, t0));
        input.prune_seen_downloads(20..40);

        // Reenters view already local: must show resting icon, not animation.
        assert!(!input.check_completing(5, b, true, false, t0 + Duration::from_millis(50)));
    }
}
