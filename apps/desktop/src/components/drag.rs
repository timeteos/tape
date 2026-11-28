//! What is dragged, and where it can be dropped: tracks, albums and artists
//! (the selection, or the row's own) go onto a tag of the sidebar.
//!
//! GPUI starts a drag only once the pointer moves; the click that ends a
//! drag is not delivered, so a row or a card stays clickable.

use gpui::prelude::*;
use gpui::{App, Context, Div, Entity, SharedString, Stateful, StyleRefinement, div, px};
use tape_app::Page;
use tape_app::{AppCommand, TagCommand};
use tape_core::{TagId, TrackId};

use crate::root::{Selection, TapeRoot, count_text};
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

/// What is carried while album cards or artist rows are dragged: the card
/// or row's album or artist. The drop takes the selection if it holds it
/// (a drag leaves the selection as it is), so a render copies no ids.
#[derive(Clone)]
pub(crate) struct DraggedCollections {
    pub(crate) page: Page,
    pub(crate) label: SharedString,
}

impl DraggedCollections {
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
            this.dispatch(AppCommand::Tags(TagCommand::AddTracksToTag {
                tag_id: tracks_tag.clone(),
                track_ids: dragged.tracks.clone(),
            }));
        }))
        .on_drop(
            cx.listener(move |this, dragged: &DraggedCollections, _, _| {
                let collections = this.selection.collections_with(&dragged.page);
                this.dispatch(AppCommand::Tags(collections.add_to_tag(tag_id.clone())));
            }),
        )
}
