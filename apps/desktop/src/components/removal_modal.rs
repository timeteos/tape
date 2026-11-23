//! File-removal confirmation with selectable details and warnings.

use gpui::prelude::*;
use gpui::{ClickEvent, Context, Window, div, px};
use tape_app::{AppCommand, DownloadScope, FileCommand, RemovalPlan};

use crate::components::confirmation::render_confirmation;
use crate::components::selectable_text::selectable_text;
use crate::components::ui::{OnClick, v_flex, warning_note};
use crate::helpers::{format_bytes, tracks_text};
use crate::root::{Overlay, TapeRoot};
use crate::theme::theme;

/// Asking to remove a scope's audio files from this device.
#[derive(Debug, Clone)]
pub(crate) struct RemovalModal {
    pub(crate) scope: DownloadScope,
    /// How the title names it: `"Moon Safari"`, `3 tracks`.
    pub(crate) name: String,
    /// `None` while it is counted.
    pub(crate) plan: Option<RemovalPlan>,
}

/// What the modal says of a plan.
#[derive(Debug, PartialEq, Eq)]
struct RemovalText {
    body: String,
    /// The last copies the removal deletes.
    warning: Option<String>,
    /// The tracks kept by an automatic-download tag.
    auto_kept: Option<String>,
    /// The track playing, kept.
    playing: Option<String>,
    /// The confirm button's label; `None`: nothing to remove.
    button: Option<String>,
}

/// `playing_title`: the title of the track playing, if the player shows it.
fn removal_text(plan: &RemovalPlan, playing_title: Option<&str>) -> RemovalText {
    let body = if plan.tracks == 0 {
        "There are no files to remove.".to_owned()
    } else {
        format!(
            "Frees {}. The tracks stay in the library: you can download them again from \
             another device.",
            format_bytes(plan.bytes),
        )
    };
    let warning = (plan.last_copies > 0).then(|| {
        if plan.last_copies == 1 {
            "1 track is only on this device: removing it deletes the last copy.".to_owned()
        } else {
            format!(
                "{} are only on this device: removing them deletes the last copy.",
                tracks_text(plan.last_copies as usize)
            )
        }
    });
    let auto_kept = (plan.auto_kept > 0).then(|| {
        let (verb, pronoun) = if plan.auto_kept == 1 {
            ("stays", "it")
        } else {
            ("stay", "them")
        };
        format!(
            "{} {verb} on this device: an automatic-download tag keeps {pronoun}. \
             Turn off the tag in Settings to remove {pronoun}.",
            tracks_text(plan.auto_kept as usize),
        )
    });
    let playing = plan.playing.as_ref().map(|_| match playing_title {
        Some(title) => format!("\"{title}\" is playing; it is kept."),
        None => "The track playing is kept.".to_owned(),
    });
    RemovalText {
        body,
        warning,
        auto_kept,
        playing,
        button: (plan.tracks > 0).then(|| format!("Remove {}", tracks_text(plan.tracks as usize))),
    }
}

impl TapeRoot {
    /// Asks to remove `scope`'s files, with what it would remove counted
    /// first.
    pub(crate) fn open_removal_modal(
        &mut self,
        scope: DownloadScope,
        name: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let modal = RemovalModal {
            scope: scope.clone(),
            name,
            plan: None,
        };
        self.open_counting(Overlay::Removal(modal), scope, window, cx, |this, plan| {
            if let Some(modal) = this.removal_mut() {
                modal.plan = Some(plan);
            }
        });
    }

    /// Opens `overlay`, which waits for what removing `scope` would do: `fill`
    /// gives it the plan. A failure closes it with an error.
    pub(crate) fn open_counting(
        &mut self,
        overlay: Overlay,
        scope: DownloadScope,
        window: &mut Window,
        cx: &mut Context<Self>,
        fill: fn(&mut Self, RemovalPlan),
    ) {
        self.open_overlay(overlay, window, cx);
        let app = self.app_shell.clone();
        // An answer counts only for this opening of the modal.
        self.ui_generation += 1;
        let generation = self.ui_generation;
        cx.spawn_in(window, async move |this, cx| {
            let plan = app.plan_removal(scope).await;
            let _ = this.update_in(cx, |this, window, cx| {
                if this.ui_generation != generation {
                    return;
                }
                match plan {
                    Ok(plan) => fill(this, plan),
                    Err(error) => {
                        this.close_overlay(window, cx);
                        this.local_error = Some(error.to_string());
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(crate) fn render_removal_modal(
        &self,
        modal: &RemovalModal,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        let t = theme();
        let playing = modal.plan.as_ref().and_then(|plan| plan.playing.clone());
        let playing_title = (self.player_view.as_ref())
            .filter(|player| playing.is_some() && player.track_id == playing)
            .map(|player| player.title.as_str());
        let text = modal
            .plan
            .as_ref()
            .map(|plan| removal_text(plan, playing_title));
        let button = text.as_ref().and_then(|text| text.button.clone());
        let scope = modal.scope.clone();
        let on_confirm: Option<OnClick> = button.is_some().then(|| {
            Box::new(cx.listener(move |this, _: &ClickEvent, window, cx| {
                this.dispatch(AppCommand::Files(FileCommand::DeleteFiles(scope.clone())));
                this.close_overlay(window, cx);
            })) as OnClick
        });

        let body = match text {
            None => div()
                .text_color(t.text_muted)
                .child(selectable_text("removal-counting", "Counting the files…"))
                .into_any_element(),
            Some(text) => v_flex()
                .gap_2()
                .text_color(t.text_muted)
                .child(selectable_text("removal-body", text.body))
                .children(text.warning.map(|warning| {
                    div()
                        .px(px(8.))
                        .py(px(8.))
                        .rounded_sm()
                        .border_1()
                        .border_color(t.warning)
                        .bg(t.warning_bg)
                        .text_color(t.text_primary)
                        .child(selectable_text("removal-warning", warning))
                }))
                .children(text.auto_kept.map(|kept| warning_note(kept)))
                .children((text.playing).map(|playing| selectable_text("removal-playing", playing)))
                .into_any_element(),
        };

        render_confirmation(
            "removal-modal",
            format!("Remove {} from this device?", modal.name),
            body,
            button.unwrap_or_else(|| "Remove".to_owned()),
            on_confirm,
            cx,
        )
    }
}

#[cfg(test)]
mod tests;
