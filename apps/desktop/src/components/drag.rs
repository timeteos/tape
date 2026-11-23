//! What is dragged, and where it can be dropped: tracks (the selection, or the
//! row's track) and albums go onto a tag of the sidebar.
//!
//! GPUI starts a drag only once the pointer moves; the click that ends a
//! drag is not delivered, so a row or a card stays clickable.

use gpui::prelude::*;
use gpui::{App, Context, Div, Entity, SharedString, Stateful, StyleRefinement, div, px};
use tape_app::{AppCommand, TagCommand};
use tape_core::{AlbumId, TagId, TrackId};

use crate::root::TapeRoot;
use crate::theme::theme;

/// What is carried while track rows are dragged: the tracks that move, in
/// list order, and the row the drag started on (for reordering a tag's
/// listing).
#[derive(Clone)]
pub(crate) struct DraggedTracks {
    pub(crate) from: Option<usize>,
    pub(crate) tracks: Vec<TrackId>,
    pub(crate) label: SharedString,
}

/// What is carried while an album card is dragged.
#[derive(Clone)]
pub(crate) struct DraggedAlbum {
    pub(crate) id: AlbumId,
    pub(crate) label: SharedString,
}

/// The small card that follows the pointer during a drag.
pub(crate) struct DragPreview {
    label: SharedString,
}

impl DragPreview {
    pub(crate) fn new(label: &SharedString, cx: &mut App) -> Entity<Self> {
        let label = label.clone();
        cx.new(|_| Self { label })
    }
}

impl Render for DragPreview {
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

/// A tag row of the sidebar that tracks and albums can be dropped on: it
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
        .drag_over::<DraggedAlbum>(move |style, _, _, _| lit(style))
        .on_drop(cx.listener(move |this, dragged: &DraggedTracks, _, _| {
            this.dispatch(AppCommand::Tags(TagCommand::AddTracksToTag {
                tag_id: tracks_tag.clone(),
                track_ids: dragged.tracks.clone(),
            }));
        }))
        .on_drop(cx.listener(move |this, dragged: &DraggedAlbum, _, _| {
            this.dispatch(AppCommand::Tags(TagCommand::AddAlbumToTag {
                tag_id: tag_id.clone(),
                album_id: dragged.id.clone(),
            }));
        }))
}
