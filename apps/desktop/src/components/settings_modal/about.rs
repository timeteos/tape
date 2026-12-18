//! Settings' About page: the version and its updates, reporting a problem,
//! and the usage statistics with what they send.

use gpui::prelude::*;
use gpui::{Context, SharedString, Window, div, px};
use tape_app::{DeviceSettingsChange, TapeMode};

use super::{SettingsPage, check_row, page, row, section};
use crate::components::selectable_text::selectable_text;
use crate::components::ui::{
    h_flex, icon, mono, muted_text, primary_button, secondary_button, v_flex, warning_note,
};
use crate::icons::Icon;
use crate::root::TapeRoot;
use crate::theme::theme;

impl TapeRoot {
    pub(super) fn about_page(&self, cx: &mut Context<Self>) -> gpui::AnyElement {
        page(
            SettingsPage::About.label(),
            "Tape on this computer",
            [self.update_settings_section(cx), self.help_settings(cx)],
        )
    }

    fn update_settings_section(&self, cx: &mut Context<Self>) -> gpui::Div {
        use crate::updater::{
            UpdateState, can_install_release, current_version_summary, format_release_summary,
            manual_update_note, store_managed,
        };

        let current_version = current_version_summary();
        if store_managed() {
            return section(
                Some("Updates"),
                [row(
                    "Current version",
                    Some(&format!(
                        "{current_version} · Updated by the Microsoft Store"
                    )),
                    div().into_any_element(),
                )],
            );
        }
        let check_button = |cx: &mut Context<Self>| {
            secondary_button(
                "check-updates",
                "Check for updates",
                Some(Box::new(cx.listener(|this, _, _, cx| {
                    this.check_for_updates(false, cx);
                }))),
            )
        };

        let mut rows = Vec::new();
        match &self.update_state {
            UpdateState::Idle => {
                rows.push(row(
                    "Current version",
                    Some(&current_version),
                    check_button(cx),
                ));
            }
            UpdateState::Checking => {
                rows.push(row(
                    "Current version",
                    Some(&format!("{current_version} · Checking for updates…")),
                    secondary_button("check-updates", "Checking…", None),
                ));
            }
            UpdateState::UpToDate => {
                rows.push(row(
                    "Current version",
                    Some(&format!("{current_version} · Up to date")),
                    check_button(cx),
                ));
            }
            UpdateState::Available(release) => {
                let target_summary = format_release_summary(release);
                let can_install = can_install_release(release);
                let action = if can_install {
                    primary_button(
                        "install-update",
                        "Install update",
                        Some(Box::new(cx.listener(|this, _, _, cx| {
                            this.install_available_update(false, cx);
                        }))),
                    )
                } else {
                    secondary_button(
                        "install-update",
                        "Open release",
                        Some(Box::new(cx.listener(|this, _, _, cx| {
                            this.install_available_update(false, cx);
                        }))),
                    )
                };
                rows.push(row(
                    "Current version",
                    Some(&current_version),
                    check_button(cx),
                ));
                rows.push(row("Update available", Some(&target_summary), action));
                if let Some(note_text) = manual_update_note(release) {
                    rows.push(
                        div()
                            .px(px(12.))
                            .py(px(8.))
                            .text_xs()
                            .text_color(theme().text_muted)
                            .child(note_text)
                            .into_any_element(),
                    );
                }
            }
            UpdateState::Installing(release) => {
                let target_summary = format!(
                    "{} · Downloading and verifying…",
                    format_release_summary(release)
                );
                rows.push(row(
                    "Current version",
                    Some(&current_version),
                    div().into_any_element(),
                ));
                rows.push(row(
                    "Installing update",
                    Some(&target_summary),
                    secondary_button("install-update", "Updating…", None),
                ));
            }
            UpdateState::ReadyToRestart { release, .. } => {
                let apply_note = if cfg!(all(target_os = "windows", target_arch = "x86_64")) {
                    "Installs when Tape closes"
                } else {
                    "Restart Tape to apply"
                };
                let target_summary = format!("{} · {apply_note}", format_release_summary(release),);
                rows.push(row(
                    "Current version",
                    Some(&current_version),
                    div().into_any_element(),
                ));
                rows.push(row(
                    "Update ready",
                    Some(&target_summary),
                    primary_button(
                        "restart-update",
                        "Restart",
                        Some(Box::new(cx.listener(|this, _, _, cx| {
                            this.restart_for_update(cx);
                        }))),
                    ),
                ));
            }
            UpdateState::Failed { release, message } => {
                rows.push(row(
                    "Current version",
                    Some(&current_version),
                    check_button(cx),
                ));
                if let Some(release) = release {
                    let target_summary = format_release_summary(release);
                    let label = if can_install_release(release) {
                        "Retry"
                    } else {
                        "Open release"
                    };
                    rows.push(row(
                        "Update available",
                        Some(&target_summary),
                        secondary_button(
                            "retry-update",
                            label,
                            Some(Box::new(cx.listener(|this, _, _, cx| {
                                this.install_available_update(false, cx);
                            }))),
                        ),
                    ));
                }
                rows.push(
                    div()
                        .px(px(12.))
                        .py(px(8.))
                        .child(warning_note(message.clone()))
                        .into_any_element(),
                );
            }
        }
        section(Some("Updates"), rows)
    }

    fn help_settings(&self, cx: &mut Context<Self>) -> gpui::Div {
        section(
            Some("Help"),
            [
                row(
                    "Report a problem",
                    Some("Tell Tape's developers what went wrong"),
                    secondary_button(
                        "report-problem",
                        "Report…",
                        Some(Box::new(cx.listener(|this, _, window, cx| {
                            this.open_bug_report(window, cx);
                        }))),
                    ),
                ),
                self.telemetry_settings(cx),
            ],
        )
    }
}

/// What the "Show what is sent" toggle shows, while it is open.
pub(crate) enum TelemetryPreview {
    Reading,
    Json(SharedString),
    Failed(SharedString),
}

impl TapeRoot {
    /// The telemetry switch, and the ping itself under "Show what is sent".
    fn telemetry_settings(&self, cx: &mut Context<Self>) -> gpui::AnyElement {
        let t = theme();
        let preview = self.telemetry_preview.as_ref();
        let chevron = if preview.is_some() {
            Icon::ChevronDown
        } else {
            Icon::ChevronRight
        };
        let toggle = h_flex()
            .id("telemetry-preview")
            .flex_none()
            .gap_1()
            .mx(px(8.))
            .mb(px(8.))
            .px(px(4.))
            .py(px(2.))
            .rounded_sm()
            .text_xs()
            .text_color(t.text_secondary)
            .cursor_pointer()
            .hover(|style| style.bg(t.ghost_hover))
            .child(icon(chevron, 12., t.icon_muted))
            .child("Show what is sent")
            .on_click(cx.listener(|this, _, window, cx| {
                this.toggle_telemetry_preview(window, cx);
            }));
        let shown = preview.map(|preview| {
            let content = match preview {
                TelemetryPreview::Reading => {
                    muted_text("telemetry-reading", "Reading…").into_any_element()
                }
                TelemetryPreview::Json(json) => mono(div())
                    .child(selectable_text("telemetry-json", json.clone()))
                    .into_any_element(),
                TelemetryPreview::Failed(error) => {
                    muted_text("telemetry-error", error.clone()).into_any_element()
                }
            };
            div()
                .id("telemetry-json-scroll")
                .mx(px(12.))
                .mb(px(10.))
                .p(px(8.))
                .max_h(px(260.))
                .overflow_y_scroll()
                // GPUI passes the wheel on to the settings list around: it
                // would scroll too. This box's own scrolling runs first.
                .on_scroll(|_, _, cx| cx.stop_propagation())
                .rounded_sm()
                .border_1()
                .border_color(t.border)
                .bg(t.bg_input)
                .text_xs()
                .child(content)
        });
        v_flex()
            .child(check_row(
                "telemetry",
                "Send usage statistics",
                None,
                self.settings.telemetry,
                Box::new(cx.listener(|this, _, _, _| {
                    let on = !this.settings.telemetry;
                    this.update_settings(DeviceSettingsChange::SetTelemetry(on));
                })),
            ))
            .child(h_flex().child(toggle))
            .children(shown)
            .into_any_element()
    }

    fn toggle_telemetry_preview(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        cx.notify();
        if self.telemetry_preview.take().is_some() {
            return;
        }
        if self.app_mode != TapeMode::App {
            self.telemetry_preview = Some(TelemetryPreview::Failed(
                "Nothing is sent until a library is open.".into(),
            ));
            return;
        }
        self.telemetry_preview = Some(TelemetryPreview::Reading);
        let client = crate::telemetry::client(window);
        let app = self.app_shell.clone();
        cx.spawn(async move |this, cx| {
            let result = app
                .telemetry_preview(client)
                .await
                .map_err(|error| error.to_string());
            let _ = this.update(cx, |this, cx| {
                // Closed meanwhile: nothing to show.
                if this.telemetry_preview.is_some() {
                    this.telemetry_preview = Some(match result {
                        Ok(json) => TelemetryPreview::Json(json.into()),
                        Err(error) => TelemetryPreview::Failed(error.into()),
                    });
                    cx.notify();
                }
            });
        })
        .detach();
    }
}
