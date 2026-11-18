//! The album's cover at full size, with what its file is.

use std::path::PathBuf;

use gpui::prelude::*;
use gpui::{Context, ObjectFit, Window, div, img, px};
use tape_app::CoverDetails;
use tape_core::BlobId;

use crate::components::ui::{modal_layer, v_flex};
use crate::helpers::format_bytes;
use crate::root::{Overlay, TapeRoot};
use crate::theme::theme;

/// The space left around the image, in pixels.
const MARGIN: f32 = 48.;
/// The caption pill under the image and the gap above it, in pixels.
const CAPTION_HEIGHT: f32 = 40.;

pub(crate) struct CoverViewer {
    /// The album's thumbnail, shown until the original is known.
    thumbnail: Option<PathBuf>,
    /// `None` while loading; the original's file, `None` if it is not on this
    /// device, or why it cannot be read.
    details: Option<Result<Option<CoverDetails>, String>>,
}

impl TapeRoot {
    pub(crate) fn open_cover_viewer(
        &mut self,
        blob: BlobId,
        thumbnail: Option<PathBuf>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let viewer = CoverViewer {
            thumbnail,
            details: None,
        };
        self.open_overlay(Overlay::Cover(viewer), window, cx);
        // An answer counts only for this opening of the viewer.
        self.ui_generation += 1;
        let generation = self.ui_generation;
        let app = self.app_shell.clone();
        cx.spawn(async move |this, cx| {
            let details = app.cover_details(blob).await;
            let _ = this.update(cx, |this, cx| {
                if this.ui_generation != generation {
                    return;
                }
                if let Some(viewer) = this.cover_viewer_mut() {
                    viewer.details = Some(details.map_err(|error| error.to_string()));
                    cx.notify();
                }
            });
        })
        .detach();
    }

    pub(crate) fn render_cover_viewer(
        &self,
        viewer: &CoverViewer,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        let t = theme();
        let original = match &viewer.details {
            Some(Ok(Some(details))) => Some(details),
            _ => None,
        };
        let path = original
            .map(|details| details.path.clone())
            .or_else(|| viewer.thumbnail.clone());
        let caption = match &viewer.details {
            None => "…".to_owned(),
            Some(Ok(Some(details))) => caption(details),
            Some(Ok(None)) => "Original not on this device".to_owned(),
            Some(Err(error)) => error.clone(),
        };
        // The image's box in pixels: a box sized by flex or percentages lets
        // the image take its own size, and it is cropped.
        let viewport = window.viewport_size();
        let width = (viewport.width - px(2. * MARGIN)).max(px(0.));
        let height = (viewport.height - px(2. * MARGIN + CAPTION_HEIGHT)).max(px(0.));
        let body = v_flex()
            .id("cover-viewer")
            .items_center()
            .gap_2()
            .children(path.map(|path| {
                img(path)
                    .w(width)
                    .h(height)
                    .flex_none()
                    .object_fit(ObjectFit::Contain)
            }))
            .child(
                // On a pill: the backdrop is light in the light theme.
                div()
                    .flex_none()
                    .px_2()
                    .py_1()
                    .rounded_md()
                    .bg(t.bg_panel)
                    .border_1()
                    .border_color(t.border_modal)
                    .text_xs()
                    .text_color(t.text_secondary)
                    .child(caption),
            )
            .on_click(cx.listener(|this, _, window, cx| this.close_overlay(window, cx)));
        modal_layer(
            "cover-viewer-modal",
            body,
            Some(Box::new(cx.listener(|this, _, window, cx| {
                this.close_overlay(window, cx);
            }))),
        )
    }
}

/// `1400 × 1400 px · JPEG · 845 KB`.
fn caption(details: &CoverDetails) -> String {
    let mut parts = vec![format!("{} × {} px", details.width, details.height)];
    parts.extend(details.format.clone());
    parts.push(format_bytes(details.size_bytes));
    parts.join(" · ")
}
