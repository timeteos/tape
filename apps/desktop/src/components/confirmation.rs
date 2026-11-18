//! The confirmation card, and the confirmation of a deletion: from the
//! library (tracks, an album) or a tag. Nothing confirms from the keyboard;
//! Escape and Cancel close it.

use gpui::prelude::*;
use gpui::{AnyElement, ClickEvent, Context, Window, div, px, rems};
use tape_app::{AppCommand, CatalogCommand, DownloadScope, TagCommand};
use tape_core::TagId;

use crate::components::ui::{OnClick, h_flex, link_button, modal_card, modal_layer};
use crate::helpers::tracks_text;
use crate::root::{Overlay, TapeRoot};
use crate::theme::theme;

/// What a confirmed deletion deletes.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Deletion {
    /// Tracks, from the library on every device.
    Tracks(DownloadScope),
    Tag(TagId),
}

/// Asking to delete.
#[derive(Debug, Clone)]
pub(crate) struct Confirmation {
    pub(crate) deletion: Deletion,
    /// How the title names it: `"Moon Safari"`, `3 tracks`.
    name: String,
    /// The tracks deleted, once counted.
    count: Option<u32>,
}

impl Confirmation {
    fn title(&self) -> String {
        match self.deletion {
            Deletion::Tracks(_) => format!("Delete {}?", self.name),
            Deletion::Tag(_) => format!("Delete tag {}?", self.name),
        }
    }

    /// `None` while the tracks are counted.
    fn body(&self) -> Option<String> {
        match self.deletion {
            Deletion::Tag(_) => Some(
                "The tag is deleted on all your devices. Its tracks stay in the library."
                    .to_owned(),
            ),
            Deletion::Tracks(_) => self.count.map(|count| {
                format!(
                    "This deletes {} from the library on all your devices, and {} on this \
                     device. This cannot be undone.",
                    tracks_text(count as usize),
                    if count == 1 {
                        "its file"
                    } else {
                        "their files"
                    },
                )
            }),
        }
    }

    fn command(&self) -> AppCommand {
        match &self.deletion {
            Deletion::Tracks(scope) => {
                AppCommand::Catalog(CatalogCommand::DeleteTracks(scope.clone()))
            }
            Deletion::Tag(tag_id) => AppCommand::Tags(TagCommand::DeleteTag {
                tag_id: tag_id.clone(),
            }),
        }
    }
}

/// A confirmation card over a backdrop: `title`, `body`, Cancel and the
/// destructive button `label`, which does nothing without `on_confirm`.
/// `id` names the elements of the modal.
pub(crate) fn render_confirmation(
    id: &'static str,
    title: String,
    body: impl IntoElement,
    label: String,
    on_confirm: Option<OnClick>,
    cx: &mut Context<TapeRoot>,
) -> AnyElement {
    let t = theme();
    let confirm = h_flex()
        .id((id, 3usize))
        .flex_none()
        .h(px(26.))
        .px(px(10.))
        .rounded_sm()
        .text_xs()
        .font_weight(gpui::FontWeight::MEDIUM)
        .bg(t.danger)
        .text_color(t.danger_on_fill)
        .child(label)
        .map(|this| match on_confirm {
            None => this.opacity(0.4),
            Some(on_confirm) => this
                .cursor_pointer()
                .hover(|style| style.bg(theme().danger_fill_hover))
                .on_click(on_confirm),
        });

    let card = modal_card(420.)
        .px(px(16.))
        .py(px(16.))
        .gap_3()
        .text_size(rems(13. / 16.))
        .child(div().font_weight(gpui::FontWeight::SEMIBOLD).child(title))
        .child(body)
        .child(
            h_flex()
                .justify_end()
                .gap_2()
                .child(link_button(
                    (id, 2usize),
                    "Cancel",
                    Some(Box::new(cx.listener(|this, _, window, cx| {
                        this.close_overlay(window, cx)
                    }))),
                ))
                .child(confirm),
        );

    modal_layer(
        id,
        card,
        Some(Box::new(cx.listener(|this, _, window, cx| {
            this.close_overlay(window, cx)
        }))),
    )
}

impl TapeRoot {
    /// Asks to delete the tracks of `scope` from the library, with how many
    /// they are counted first.
    pub(crate) fn open_delete_tracks_modal(
        &mut self,
        scope: DownloadScope,
        name: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let deletion = Deletion::Tracks(scope.clone());
        let confirmation = Confirmation {
            deletion: deletion.clone(),
            name,
            count: None,
        };
        let overlay = Overlay::Confirm(confirmation);
        self.open_counting(overlay, scope, window, cx, |this, plan| {
            if let Some(confirmation) = this.confirm_mut() {
                confirmation.count = Some(plan.scope_tracks);
            }
        });
    }

    /// Asks to delete a tag; `name` is its name in quotes.
    pub(crate) fn open_delete_tag_modal(
        &mut self,
        tag_id: TagId,
        name: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let confirmation = Confirmation {
            deletion: Deletion::Tag(tag_id),
            name,
            count: None,
        };
        self.open_overlay(Overlay::Confirm(confirmation), window, cx);
    }

    pub(crate) fn render_confirmation_modal(
        &self,
        confirmation: &Confirmation,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let t = theme();
        let body = confirmation.body();
        let on_confirm: Option<OnClick> = body.is_some().then(|| {
            Box::new(cx.listener(|this, _: &ClickEvent, window, cx| {
                let Some(confirmation) = this.confirm_mut().map(|c| c.clone()) else {
                    return;
                };
                if matches!(confirmation.deletion, Deletion::Tracks(_)) {
                    this.clear_selection();
                }
                this.dispatch(confirmation.command());
                this.close_overlay(window, cx);
            })) as OnClick
        });
        render_confirmation(
            "confirmation-modal",
            confirmation.title(),
            div()
                .text_color(t.text_muted)
                .child(body.unwrap_or_else(|| "Counting the tracks…".to_owned())),
            "Delete".to_owned(),
            on_confirm,
            cx,
        )
    }
}

#[cfg(test)]
mod tests;
