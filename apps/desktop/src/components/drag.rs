//! What is dragged, and where it can be dropped: tracks, albums and artists
//! (the selection, or the row's own) go onto a tag of the sidebar.
//!
//! GPUI starts a drag only once the pointer moves; the click that ends a
//! drag is not delivered, so a row or a card stays clickable.

use gpui::prelude::*;
use gpui::{
    App, AvailableSpace, Context, Div, Entity, ExternalDragPayload, FileDragPaths, Pixels, Point,
    SharedString, Stateful, StyleRefinement, canvas, div, px,
};
use tape_app::{AppCommand, ExportScope, Page, TagCommand};
use tape_core::{TagId, TrackId};

use crate::root::{Selection, TapeRoot, count_text};
use crate::theme::theme;

/// GPUI needs a value when the source is painted. Resolve its tracks only
/// when GPUI starts the drag, then keep the same selection until the drop.
#[derive(Default)]
pub(crate) struct DraggedTracks(std::cell::OnceCell<TrackDrag>);

impl DraggedTracks {
    pub(crate) fn start(&self, drag: TrackDrag, cx: &mut App) -> Entity<DragPreview> {
        self.start_at(drag, Point::default(), cx)
    }

    pub(crate) fn start_at(
        &self,
        drag: TrackDrag,
        offset: Point<Pixels>,
        cx: &mut App,
    ) -> Entity<DragPreview> {
        let drag = self.0.get_or_init(|| drag);
        DragPreview::at_offset(&drag.label, offset, cx)
    }

    pub(crate) fn get(&self) -> Option<&TrackDrag> {
        self.0.get()
    }
}

pub(crate) struct TrackDrag {
    pub(crate) from: Option<usize>,
    pub(crate) tracks: Vec<TrackId>,
    pub(crate) label: SharedString,
}

/// What is carried while album cards or artist rows are dragged: the card
/// or row's album or artist. Resolved lazily on drag start when used from a
/// list/grid, or eagerly for standalone cards (Home).
#[derive(Default)]
pub(crate) struct DraggedCollections(std::cell::OnceCell<CollectionDrag>);

pub(crate) struct CollectionDrag {
    pub(crate) page: Page,
    pub(crate) label: SharedString,
}

impl DraggedCollections {
    /// `page`'s album or artist, named `title`, or the selection it is in.
    pub(crate) fn of(selection: &Selection, page: &Page, title: &str) -> Self {
        let cell = std::cell::OnceCell::new();
        let _ = cell.set(CollectionDrag::of(selection, page, title));
        Self(cell)
    }

    pub(crate) fn start_at(
        &self,
        drag: CollectionDrag,
        offset: Point<Pixels>,
        cx: &mut App,
    ) -> Entity<DragPreview> {
        let drag = self.0.get_or_init(|| drag);
        DragPreview::at_offset(&drag.label, offset, cx)
    }

    pub(crate) fn get(&self) -> Option<&CollectionDrag> {
        self.0.get()
    }
}

impl CollectionDrag {
    /// `page`'s album or artist, named `title`, or the selection it is in.
    pub(crate) fn of(selection: &Selection, page: &Page, title: &str) -> Self {
        let count = if selection.contains(page) {
            selection.len()
        } else {
            1
        };
        let label = match count {
            1 => title.to_owned().into(),
            _ => count_text(page, count).into(),
        };
        Self {
            page: page.clone(),
            label,
        }
    }
}

/// What is carried while a tag row, card or tile is dragged out of the window.
#[derive(Clone)]
pub(crate) struct DraggedTag {
    pub(crate) id: TagId,
    pub(crate) label: SharedString,
}

/// The small card that follows the pointer during a drag.
pub(crate) struct DragPreview {
    label: SharedString,
    offset: Point<Pixels>,
}

impl DragPreview {
    pub(crate) fn new(label: &SharedString, cx: &mut App) -> Entity<Self> {
        Self::at_offset(label, Point::default(), cx)
    }

    fn at_offset(label: &SharedString, offset: Point<Pixels>, cx: &mut App) -> Entity<Self> {
        let label = label.clone();
        cx.new(|_| Self { label, offset })
    }
}

impl Render for DragPreview {
    fn render(&mut self, _window: &mut gpui::Window, _cx: &mut Context<Self>) -> impl IntoElement {
        let t = theme();
        let mut card = div()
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
            .into_any_element();
        let offset = self.offset;
        if offset == Point::default() {
            return card;
        }
        // The catalog's GPUI drag source spans the list. Place the card at
        // the pressed row's original offset within that source.
        canvas(
            move |bounds, window, cx| {
                card.prepaint_as_root(
                    bounds.origin + offset,
                    AvailableSpace::min_size(),
                    window,
                    cx,
                );
                card
            },
            |_, mut card, window, cx| card.paint(window, cx),
        )
        .into_any_element()
    }
}

/// A tag row of the sidebar that tracks, albums and artists can be dropped on: it
/// lights up while one hovers it.
pub(crate) fn tag_drop_target(
    row: Stateful<Div>,
    tag_id: TagId,
    cx: &mut Context<TapeRoot>,
) -> Stateful<Div> {
    let lit = |style: StyleRefinement| {
        let t = theme();
        style.bg(t.ghost_selected).border_1().border_color(t.accent)
    };
    let tracks_tag = tag_id.clone();
    row.drag_over::<DraggedTracks>(move |style, _, _, _| lit(style))
        .drag_over::<DraggedCollections>(move |style, _, _, _| lit(style))
        .on_drop(cx.listener(move |this, dragged: &DraggedTracks, _, _| {
            if let Some(dragged) = dragged.get() {
                this.dispatch(AppCommand::Tags(TagCommand::AddTracksToTag {
                    tag_id: tracks_tag.clone(),
                    track_ids: dragged.tracks.clone(),
                }));
            }
        }))
        .on_drop(
            cx.listener(move |this, dragged: &DraggedCollections, _, _| {
                if let Some(dragged) = dragged.get() {
                    let collections = this.selection.collections_with(&dragged.page);
                    this.dispatch(AppCommand::Tags(collections.add_to_tag(tag_id.clone())));
                }
            }),
        )
}

/// Makes a tag row, card or tile draggable out of the window to export its
/// tracks, `.m3u8` playlist and tag image.
pub(crate) fn tag_drag_source(
    element: Stateful<Div>,
    tag_id: TagId,
    tag_name: SharedString,
    cx: &mut Context<TapeRoot>,
) -> Stateful<Div> {
    let root = cx.entity().clone();
    element
        .on_drag(
            DraggedTag {
                id: tag_id,
                label: tag_name,
            },
            |dragged, _, _, cx| DragPreview::new(&dragged.label, cx),
        )
        .external_drag_payload(move |dragged: &DraggedTag, _, cx| {
            let id = dragged.id.clone();
            root.update(cx, |root, cx| {
                root.stage_external_drag(ExportScope::Tag(id), cx)
            })
        })
}

impl TapeRoot {
    /// Stages tagged copies for an outbound OS file drag. Returns `None` (and
    /// shows a toast) if nothing could be exported.
    pub(crate) fn stage_external_drag(
        &mut self,
        scope: ExportScope,
        cx: &mut Context<Self>,
    ) -> Option<ExternalDragPayload> {
        if !self.status_view.can_import {
            return None;
        }
        match pollster::block_on(self.app_shell.export_for_drag(scope)) {
            Ok(report) if !report.items.is_empty() => {
                let mut warnings = Vec::new();
                if !report.missing.is_empty() {
                    let count = report.missing.len();
                    warnings.push(format!(
                        "{count} track{} not on this device, skipped",
                        if count == 1 { " is" } else { "s are" }
                    ));
                }
                if !report.failed.is_empty() {
                    let count = report.failed.len();
                    warnings.push(format!(
                        "{count} item{} failed to export",
                        if count == 1 { "" } else { "s" }
                    ));
                }
                if !warnings.is_empty() {
                    self.show_toast(format!("{}.", warnings.join("; ")), true, cx);
                }
                Some(ExternalDragPayload::Files(FileDragPaths::new(report.items)))
            }
            Ok(report) => {
                if !report.missing.is_empty() {
                    let count = report.missing.len();
                    self.show_toast(
                        format!(
                            "Nothing to export: {} not on this device.",
                            if count == 1 {
                                "this track is".to_owned()
                            } else {
                                format!("{count} tracks are")
                            }
                        ),
                        true,
                        cx,
                    );
                } else if let Some(first) = report.failed.first() {
                    self.show_toast(format!("Export failed: {first}"), false, cx);
                }
                None
            }
            Err(error) => {
                self.show_toast(format!("Export failed: {error}"), false, cx);
                None
            }
        }
    }
}
