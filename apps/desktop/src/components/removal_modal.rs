use gpui::prelude::*;
use gpui::{Context, div, px};
use tape_app::{AppCommand, DownloadScope, RemovalPlan};

use crate::components::modal::modal_layer;
use crate::helpers::format_bytes;
use crate::root::TapeRoot;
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
    /// The track playing, kept.
    playing: Option<String>,
    /// The confirm button's label; `None`: nothing to remove.
    button: Option<String>,
}

fn tracks(count: u32) -> String {
    if count == 1 {
        "1 track".to_owned()
    } else {
        format!("{count} tracks")
    }
}

/// `playing_title`: the title of the track playing, if the player shows it.
fn removal_text(plan: &RemovalPlan, playing_title: Option<&str>) -> RemovalText {
    let kept = u32::from(plan.playing.is_some());
    let removed = plan.tracks.saturating_sub(kept);
    let body = if plan.tracks == 0 {
        "None of its files are on this device.".to_owned()
    } else {
        format!(
            "Frees {}{}. The tracks stay in the library: you can download them again from \
             another device.",
            if kept > 0 { "up to " } else { "" },
            format_bytes(plan.bytes),
        )
    };
    let warning = (plan.last_copies > 0).then(|| {
        if plan.last_copies == 1 {
            "1 track is only on this device: removing it deletes the last copy.".to_owned()
        } else {
            format!(
                "{} are only on this device: removing them deletes the last copy.",
                tracks(plan.last_copies)
            )
        }
    });
    let playing = plan.playing.as_ref().map(|_| match playing_title {
        Some(title) => format!("\"{title}\" is playing; it is kept."),
        None => "The track playing is kept.".to_owned(),
    });
    RemovalText {
        body,
        warning,
        playing,
        button: (removed > 0).then(|| format!("Remove {}", tracks(removed))),
    }
}

impl TapeRoot {
    /// Asks to remove `scope`'s files, with what it would remove counted
    /// first.
    pub(crate) fn open_removal_modal(
        &mut self,
        scope: DownloadScope,
        name: String,
        cx: &mut Context<Self>,
    ) {
        self.close_menus_and_modals();
        self.removal_modal = Some(RemovalModal {
            scope: scope.clone(),
            name,
            plan: None,
        });
        let app = self.app_shell.clone();
        cx.spawn(async move |this, cx| {
            let plan = app.plan_removal(scope.clone()).await;
            let _ = this.update(cx, |this, cx| {
                if !this
                    .removal_modal
                    .as_ref()
                    .is_some_and(|m| m.scope == scope)
                {
                    return;
                }
                match plan {
                    Ok(plan) => {
                        if let Some(modal) = this.removal_modal.as_mut() {
                            modal.plan = Some(plan);
                        }
                    }
                    Err(error) => {
                        this.removal_modal = None;
                        this.local_error = Some(error.message);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(crate) fn close_removal_modal(&mut self) {
        self.removal_modal = None;
    }

    pub(crate) fn render_removal_modal(&self, cx: &mut Context<Self>) -> gpui::AnyElement {
        let Some(modal) = self.removal_modal.clone() else {
            return div().into_any_element();
        };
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

        let remove = div()
            .id("removal-confirm")
            .flex_none()
            .h(px(26.))
            .px(px(10.))
            .rounded_sm()
            .flex()
            .items_center()
            .text_size(px(12.))
            .font_weight(gpui::FontWeight::MEDIUM)
            .bg(t.danger)
            .text_color(t.danger_on_fill)
            .child(button.clone().unwrap_or_else(|| "Remove".to_owned()))
            .map(|this| {
                if button.is_none() {
                    this.opacity(0.4)
                } else {
                    this.cursor_pointer()
                        .hover(|style| style.bg(theme().danger_fill_hover))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.dispatch(AppCommand::DeleteFiles(scope.clone()));
                            this.close_removal_modal();
                            cx.notify();
                        }))
                }
            });

        let body = match text {
            None => div()
                .text_color(t.text_muted)
                .child("Counting the files…")
                .into_any_element(),
            Some(text) => div()
                .flex()
                .flex_col()
                .gap_2()
                .text_color(t.text_muted)
                .child(text.body)
                .children(text.warning.map(|warning| {
                    div()
                        .px_2()
                        .py_2()
                        .rounded_sm()
                        .border_1()
                        .border_color(t.warning)
                        .bg(t.warning_bg)
                        .text_color(t.text_primary)
                        .child(warning)
                }))
                .children(text.playing)
                .into_any_element(),
        };

        let card = div()
            .w(px(420.))
            .px_4()
            .py_4()
            .bg(t.bg_surface)
            .border_1()
            .border_color(t.border_modal)
            .rounded_lg()
            .shadow_lg()
            .flex()
            .flex_col()
            .gap_3()
            .text_size(px(13.))
            .child(
                div()
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .child(format!("Remove {} from this device?", modal.name)),
            )
            .child(body)
            .child(
                div()
                    .flex()
                    .justify_end()
                    .items_center()
                    .gap_2()
                    .child(Self::ghost_text_button(
                        "cancel-removal",
                        "Cancel",
                        cx.listener(|this, _, _, cx| {
                            this.close_removal_modal();
                            cx.notify();
                        }),
                    ))
                    .child(remove),
            );

        modal_layer(
            "removal-modal-backdrop",
            card,
            Some(Box::new(cx.listener(|this, _, _, cx| {
                this.close_removal_modal();
                cx.notify();
            }))),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tape_core::TrackId;

    #[test]
    fn the_last_copies_are_warned_of_and_still_removed() {
        let plan = RemovalPlan {
            tracks: 10,
            bytes: 46_000_000,
            last_copies: 2,
            playing: None,
        };
        let text = removal_text(&plan, None);
        assert_eq!(
            text.body,
            "Frees 46.0 MB. The tracks stay in the library: you can download them again \
             from another device."
        );
        assert_eq!(
            text.warning.as_deref(),
            Some("2 tracks are only on this device: removing them deletes the last copy.")
        );
        assert_eq!(text.playing, None);
        assert_eq!(text.button.as_deref(), Some("Remove 10 tracks"));
    }

    #[test]
    fn the_track_playing_is_kept_and_not_counted() {
        let plan = RemovalPlan {
            tracks: 1,
            bytes: 5_000_000,
            last_copies: 0,
            playing: Some(TrackId("t".to_owned())),
        };
        let text = removal_text(&plan, Some("La Femme d'Argent"));
        assert!(text.body.starts_with("Frees up to 5.0 MB."));
        assert_eq!(text.warning, None);
        assert_eq!(
            text.playing.as_deref(),
            Some("\"La Femme d'Argent\" is playing; it is kept.")
        );
        // Nothing else to remove.
        assert_eq!(text.button, None);
    }

    #[test]
    fn nothing_here_is_nothing_to_remove() {
        let text = removal_text(&RemovalPlan::default(), None);
        assert_eq!(text.body, "None of its files are on this device.");
        assert_eq!(text.button, None);
    }
}
