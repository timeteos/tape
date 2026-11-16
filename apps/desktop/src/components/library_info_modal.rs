use std::time::{Duration, Instant};

use gpui::prelude::*;
use gpui::{Context, SharedString, div, px, relative};

use tape_app::{AppCommand, DeviceCommand, NotificationCommand};

use crate::components::modal::modal_layer;
use crate::icons::Icon;
use crate::root::TapeRoot;
use crate::theme::theme;

/// A second click on "Leave library" counts only this long after the first,
/// so that a double click does not skip the warning.
const LEAVE_CONFIRM_DELAY: Duration = Duration::from_millis(600);

/// The library export (`TapeApp::export_library`).
pub(crate) enum Export {
    Choosing,
    Running(std::path::PathBuf, tape_app::ExportProgress),
    Done(
        std::path::PathBuf,
        tape_app::AppResult<tape_app::ExportReport>,
    ),
}

impl Export {
    /// What the Files section says of it.
    fn message(&self) -> String {
        match self {
            Self::Choosing => "Choose an export folder…".into(),
            Self::Running(folder, progress) => {
                let work = match progress.phase {
                    tape_app::ExportPhase::Preparing => "Preparing export…".to_owned(),
                    tape_app::ExportPhase::Tracks => format!(
                        "Exporting tracks: {} / {}",
                        progress.processed, progress.total
                    ),
                    tape_app::ExportPhase::Playlists => "Writing playlists…".to_owned(),
                };
                format!("{work} · {}", folder.display())
            }
            Self::Done(_, Err(error)) => format!("Export failed: {error}"),
            Self::Done(folder, Ok(report)) => {
                let mut text = format!(
                    "Exported {} tracks and {} playlists to {}.",
                    report.exported,
                    report.playlists,
                    folder.display()
                );
                if !report.missing.is_empty() {
                    text.push_str(&format!(
                        " {} not on this device, skipped: {}.",
                        report.missing.len(),
                        first_few(&report.missing)
                    ));
                }
                if !report.failed.is_empty() {
                    text.push_str(&format!(
                        " {} failed: {}.",
                        report.failed.len(),
                        first_few(&report.failed)
                    ));
                }
                text
            }
        }
    }
}

fn first_few(items: &[String]) -> String {
    let mut text = items.iter().take(3).cloned().collect::<Vec<_>>().join("; ");
    if items.len() > 3 {
        text.push_str(&format!("; and {} more", items.len() - 3));
    }
    text
}

impl TapeRoot {
    /// Asks for a folder, then exports the library into it.
    fn export_library(&mut self, cx: &mut Context<Self>) {
        if matches!(self.export, Some(Export::Choosing | Export::Running(..))) {
            return;
        }
        self.export = Some(Export::Choosing);
        cx.notify();
        let folder = cx.prompt_for_paths(gpui::PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some("Export".into()),
        });
        let app = self.app_shell.clone();
        cx.spawn(async move |this, cx| {
            let paths = match folder.await {
                Ok(Ok(Some(paths))) => paths,
                result => {
                    let _ = this.update(cx, |this, cx| {
                        this.export = match result {
                            Ok(Err(error)) => Some(Export::Done(
                                std::path::PathBuf::new(),
                                Err(tape_app::AppError::Failed(error.to_string())),
                            )),
                            _ => None,
                        };
                        cx.notify();
                    });
                    return;
                }
            };
            let Some(folder) = paths.into_iter().next() else {
                return;
            };
            let _ = this.update(cx, |this, cx| {
                this.export = Some(Export::Running(
                    folder.clone(),
                    tape_app::ExportProgress::default(),
                ));
                cx.notify();
            });
            let (updates, mut progress) =
                tokio::sync::watch::channel(tape_app::ExportProgress::default());
            let export = app.export_library_with_progress(folder.clone(), move |progress| {
                updates.send_replace(progress);
            });
            let mut export = std::pin::pin!(export);
            let report = loop {
                tokio::select! {
                    report = &mut export => break report,
                    changed = progress.changed() => {
                        if changed.is_err() { break export.await; }
                        let current = *progress.borrow_and_update();
                        let _ = this.update(cx, |this, cx| {
                            this.export = Some(Export::Running(folder.clone(), current));
                            cx.notify();
                        });
                    }
                }
            };
            let _ = this.update(cx, |this, cx| {
                this.export = Some(Export::Done(folder, report));
                cx.notify();
            });
        })
        .detach();
    }

    pub(crate) fn open_settings_modal(&mut self) {
        self.close_search_modal();
        self.library_setup_modal = None;
        self.close_library_info_modal();
        self.is_settings_modal_open = true;
        self.dispatch(AppCommand::Notifications(
            NotificationCommand::RefreshNotificationPermission,
        ));
    }

    pub(crate) fn close_settings_modal(&mut self) {
        self.is_settings_modal_open = false;
    }

    pub(crate) fn open_library_info_modal(&mut self) {
        self.close_search_modal();
        self.library_setup_modal = None;
        self.is_settings_modal_open = false;
        self.is_library_info_modal_open = true;
        self.leave_armed_at = None;
        self.dispatch(AppCommand::Devices(DeviceCommand::RefreshDeviceName));
    }

    pub(crate) fn close_library_info_modal(&mut self) {
        self.is_library_info_modal_open = false;
        self.leave_armed_at = None;
    }

    /// A click on the leave button: the first arms it, a second one, after
    /// the delay, leaves.
    fn click_leave(&mut self) {
        if self.is_leaving_library {
            return;
        }
        match self.leave_armed_at {
            None => self.leave_armed_at = Some(Instant::now()),
            Some(armed_at) if armed_at.elapsed() >= LEAVE_CONFIRM_DELAY => {
                self.is_leaving_library = true;
                self.local_error = None;
                self.dispatch(AppCommand::LeaveLibrary);
                // Not sent: nothing will answer, so do not wait for it.
                if self.local_error.is_some() {
                    self.is_leaving_library = false;
                    self.leave_armed_at = None;
                }
            }
            Some(_) => {}
        }
    }

    pub(crate) fn render_settings_modal(&self, cx: &mut Context<Self>) -> gpui::AnyElement {
        if !self.is_settings_modal_open {
            return div().into_any_element();
        }

        self.render_header_modal(
            "settings-modal",
            "Settings",
            self.notification_settings(cx),
            cx.listener(|this, _, _, cx| {
                this.close_settings_modal();
                cx.notify();
            }),
        )
    }

    fn notification_settings(&self, cx: &mut Context<Self>) -> Vec<gpui::AnyElement> {
        if self.app_commands.is_none() {
            return vec![
                div()
                    .text_color(theme().text_muted)
                    .child("Open a library to configure notifications.")
                    .into_any_element(),
            ];
        }
        use tape_app::NotificationPermission as Permission;
        let preferences = self.status_view.notification_preferences;
        let permission = self.status_view.notification_permission;
        let label = match permission {
            Permission::Granted | Permission::NotRequired => "Notifications allowed",
            Permission::Denied => "Notifications disabled in system settings",
            Permission::NotDetermined => "Permission needed",
            Permission::Unsupported => "Notifications unavailable",
            Permission::Unknown => "Checking notification permission…",
        };
        vec![
            div()
                .font_weight(gpui::FontWeight::SEMIBOLD)
                .child("Notifications")
                .into_any_element(),
            div()
                .text_sm()
                .text_color(theme().text_muted)
                .child(label)
                .into_any_element(),
            Self::header_button(
                "notification-permission",
                if self.status_view.notification_permission_pending {
                    "Waiting for permission…"
                } else {
                    "Allow notifications"
                },
                false,
                cx.listener(|this, _, _, cx| {
                    this.dispatch(AppCommand::Notifications(
                        NotificationCommand::RequestNotificationPermission,
                    ));
                    cx.notify();
                }),
            ),
            Self::header_button(
                "notification-download-errors",
                format!(
                    "Download errors: {}",
                    if preferences.download_errors {
                        "On"
                    } else {
                        "Off"
                    }
                ),
                preferences.download_errors,
                cx.listener(move |this, _, _, cx| {
                    this.dispatch(AppCommand::Notifications(
                        NotificationCommand::SetNotificationPreferences {
                            download_errors: Some(!preferences.download_errors),
                            now_playing: None,
                        },
                    ));
                    cx.notify();
                }),
            ),
            Self::header_button(
                "notification-now-playing",
                format!(
                    "Track changes: {}",
                    if preferences.now_playing { "On" } else { "Off" }
                ),
                preferences.now_playing,
                cx.listener(move |this, _, _, cx| {
                    this.dispatch(AppCommand::Notifications(
                        NotificationCommand::SetNotificationPreferences {
                            download_errors: None,
                            now_playing: Some(!preferences.now_playing),
                        },
                    ));
                    cx.notify();
                }),
            ),
        ]
    }

    pub(crate) fn render_library_info_modal(&self, cx: &mut Context<Self>) -> gpui::AnyElement {
        if !self.is_library_info_modal_open {
            return div().into_any_element();
        }

        let t = theme();
        let card = div()
            .w(px(480.))
            .max_w_full()
            .py_1()
            .bg(t.bg_surface)
            .border_1()
            .border_color(t.border_modal)
            .rounded_lg()
            .shadow_lg()
            .flex()
            .flex_col()
            .child(self.render_library_info_header(cx))
            .child(Self::sidebar_divider())
            .child(self.render_devices_section(cx))
            .child(Self::sidebar_divider())
            .child(self.render_downloads_section(cx))
            .child(Self::sidebar_divider())
            .child(self.render_leave_section(cx));

        modal_layer(
            "library-info-modal",
            card,
            Some(Box::new(cx.listener(|this, _, _, cx| {
                this.close_library_info_modal();
                cx.notify();
            }))),
        )
    }

    fn render_header_modal(
        &self,
        id: &'static str,
        title: impl Into<String>,
        children: Vec<gpui::AnyElement>,
        on_close: impl Fn(&gpui::ClickEvent, &mut gpui::Window, &mut gpui::App) + 'static,
    ) -> gpui::AnyElement {
        let t = theme();
        let card = div()
            .w(px(520.))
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
            .child(
                div()
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .child(title.into()),
            )
            .children(children)
            .child(div().flex().justify_end().child(Self::header_button(
                "close-header-modal",
                "Close",
                false,
                on_close,
            )));
        modal_layer(id, card, None)
    }

    /// The library's name, and closing.
    fn render_library_info_header(&self, cx: &mut Context<Self>) -> gpui::AnyElement {
        let t = theme();
        div()
            .w_full()
            .h(px(40.))
            .flex_none()
            .px(px(10.))
            .flex()
            .items_center()
            .justify_between()
            .gap_2()
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_size(px(14.))
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .text_color(t.text_primary)
                    .child(self.library_info_view.library_name.clone()),
            )
            .child(Self::ghost_icon_button(
                "close-library-info",
                Icon::Close,
                cx.listener(|this, _, _, cx| {
                    this.close_library_info_modal();
                    cx.notify();
                }),
            ))
            .into_any_element()
    }

    /// A section's title line: the title, and what acts on the section at
    /// its end.
    fn modal_section_title(
        title: &'static str,
        end_slot: Option<gpui::AnyElement>,
    ) -> gpui::AnyElement {
        div()
            .w_full()
            .h(px(32.))
            .flex_none()
            .flex()
            .items_center()
            .justify_between()
            .gap_2()
            .text_size(px(13.))
            .font_weight(gpui::FontWeight::SEMIBOLD)
            .text_color(theme().text_primary)
            .child(title)
            .children(end_slot)
            .into_any_element()
    }

    /// The members of the library, and adding one with a pairing code.
    fn render_devices_section(&self, cx: &mut Context<Self>) -> gpui::AnyElement {
        let t = theme();
        let info = &self.library_info_view;
        let add = info.invitation_code.is_none().then(|| {
            Self::ghost_text_button(
                "invite-device",
                "Add a device",
                cx.listener(|this, _, _, cx| {
                    this.dispatch(AppCommand::Devices(DeviceCommand::InviteDevice));
                    cx.notify();
                }),
            )
        });
        let mut section = div()
            .px(px(10.))
            .pb_1()
            .flex()
            .flex_col()
            .child(Self::modal_section_title("Devices", add));
        for device in &info.devices {
            let status = if device.this_device {
                "this device".to_owned()
            } else {
                sync_status(&device.sync)
            };
            let mut row = div()
                .id(SharedString::from(format!("device-{}", device.id)))
                .w_full()
                .h(px(28.))
                .flex_none()
                .flex()
                .items_center()
                .gap_2()
                .text_size(px(13.))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .text_color(t.text_primary)
                        .child(device.name.clone()),
                )
                .child(
                    div()
                        .flex_none()
                        .max_w(px(200.))
                        .truncate()
                        .text_size(px(12.))
                        .text_color(t.text_muted)
                        .child(status),
                );
            if !device.this_device {
                let device_id = device.id.clone();
                row = row.child(Self::ghost_text_button(
                    SharedString::from(format!("remove-device-{}", device.id)),
                    "Remove",
                    cx.listener(move |this, _, _, cx| {
                        this.dispatch(AppCommand::Devices(DeviceCommand::RemoveDevice {
                            device_id: device_id.clone(),
                        }));
                        cx.notify();
                    }),
                ));
            }
            section = section.child(row);
        }
        if let Some(code) = &info.invitation_code {
            section = section.child(
                div()
                    .mt_1()
                    .mb_1()
                    .px_3()
                    .py_3()
                    .bg(t.bg_input)
                    .border_1()
                    .border_color(t.border_input)
                    .rounded_sm()
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap_2()
                    .child(
                        div()
                            .text_3xl()
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .text_color(t.text_primary)
                            .child(code.clone()),
                    )
                    .child(
                        div()
                            .text_size(px(12.))
                            .text_center()
                            .text_color(t.text_muted)
                            .child(
                                "On the other device, choose \"Join a library\" and type this \
                                 code. It works once, for 5 minutes, on this network.",
                            ),
                    )
                    .child(Self::ghost_text_button(
                        "cancel-invitation",
                        "Cancel",
                        cx.listener(|this, _, _, cx| {
                            this.dispatch(AppCommand::Devices(DeviceCommand::CancelInvitation));
                            cx.notify();
                        }),
                    )),
            );
        }
        if let Some(message) = &info.devices_message {
            section = section.child(
                div()
                    .text_size(px(12.))
                    .text_color(t.text_muted)
                    .child(message.clone()),
            );
        }
        section.into_any_element()
    }

    /// The library's files on this device: downloading, cancelling or
    /// removing them all, and what came of the last request.
    fn render_downloads_section(&self, cx: &mut Context<Self>) -> gpui::AnyElement {
        let t = theme();
        let muted = |text: String| {
            div()
                .w_full()
                .truncate()
                .text_size(px(12.))
                .text_color(t.text_muted)
                .child(text)
        };
        // Exporting needs the importer, as importing does (ADR 0006).
        let export = self.status_view.can_import.then(|| {
            let running = matches!(self.export, Some(Export::Choosing | Export::Running(..)));
            Self::ghost_text_button(
                "export-library",
                if running { "Exporting…" } else { "Export…" },
                cx.listener(|this, _, _, cx| this.export_library(cx)),
            )
        });
        let export_message = self.export.as_ref().map(|export| {
            div()
                .w_full()
                .text_size(px(12.))
                .text_color(t.text_muted)
                .flex()
                .flex_col()
                .gap_1()
                .child(export.message())
                .when_some(
                    match export {
                        Export::Running(_, progress) => Some(progress),
                        _ => None,
                    },
                    |container, progress| {
                        let fraction = if progress.total > 0 {
                            progress.processed as f32 / progress.total as f32
                        } else if progress.phase == tape_app::ExportPhase::Playlists {
                            1.
                        } else {
                            0.
                        };
                        container.child(
                            div().w_full().h(px(4.)).rounded_sm().bg(t.divider).child(
                                div()
                                    .h_full()
                                    .rounded_sm()
                                    .bg(t.accent)
                                    .w(relative(fraction.clamp(0., 1.))),
                            ),
                        )
                    },
                )
        });
        div()
            .px(px(10.))
            .pb_1()
            .flex()
            .flex_col()
            .gap_1()
            .child(Self::modal_section_title("Files", export))
            .child(muted(
                self.library_info_view.files_path.display().to_string(),
            ))
            .children(self.render_collection_files(
                "library-files",
                tape_app::DownloadScope::Library,
                "this library's files".to_owned(),
                &self.tags_view.library_files,
                cx,
            ))
            .children(self.downloads_view.message.clone().map(muted))
            .children(export_message)
            .into_any_element()
    }

    /// Leaving the library: a first click arms the button and shows what is
    /// lost, a second one leaves.
    fn render_leave_section(&self, cx: &mut Context<Self>) -> gpui::AnyElement {
        let t = theme();
        let leaving = self.is_leaving_library;
        let armed = self.leave_armed_at.is_some() && !leaving;
        let alone = self
            .library_info_view
            .devices
            .iter()
            .all(|device| device.this_device);
        let warning = if alone {
            "This is the only device in this library. Leaving deletes it for good: its \
             tracks, tags and listening history, and the files no other library uses. The \
             originals you imported from are not touched."
        } else {
            "Changes that have not reached another device will be lost. Files no other \
             library uses are deleted from this device, including any that only this \
             device has. To come back, this device has to be paired again."
        };
        let label = if leaving {
            "Leaving…"
        } else if armed {
            "Click again to leave"
        } else {
            "Leave library"
        };
        let button = div()
            .id("leave-library")
            .w_full()
            .h(px(36.))
            .flex_none()
            .rounded_sm()
            .border_1()
            .border_color(t.danger_border)
            .flex()
            .items_center()
            .justify_center()
            .text_size(px(13.))
            .font_weight(gpui::FontWeight::MEDIUM)
            .when(leaving, |this| this.text_color(t.text_muted))
            .when(!leaving && armed, |this| {
                this.bg(t.danger)
                    .border_color(t.danger)
                    .text_color(t.danger_on_fill)
                    .cursor_pointer()
                    .hover(|style| style.bg(theme().danger_fill_hover))
            })
            .when(!leaving && !armed, |this| {
                this.text_color(t.danger_text)
                    .cursor_pointer()
                    .hover(|style| style.bg(theme().danger_hover))
            })
            .child(label)
            .on_click(cx.listener(|this, _, _, cx| {
                this.click_leave();
                cx.notify();
            }));
        div()
            .px(px(10.))
            .py_2()
            .flex()
            .flex_col()
            .gap_2()
            .when(armed, |this| {
                this.child(
                    div()
                        .text_size(px(12.))
                        .text_color(t.text_error)
                        .child(warning),
                )
            })
            .child(button)
            .when(armed, |this| {
                this.child(div().flex().justify_center().child(Self::ghost_text_button(
                    "cancel-leave-library",
                    "Cancel",
                    cx.listener(|this, _, _, cx| {
                        this.leave_armed_at = None;
                        cx.notify();
                    }),
                )))
            })
            .into_any_element()
    }
}

/// One line about syncing with a device.
fn sync_status(sync: &tape_app::DeviceSyncViewModel) -> String {
    use tape_app::SyncProblem;
    if let Some(progress) = sync.progress {
        return if progress.to_send > 0 {
            format!("sending {}/{}", progress.sent, progress.to_send)
        } else if progress.to_receive > 0 {
            format!("receiving {}/{}", progress.received, progress.to_receive)
        } else {
            "syncing".to_owned()
        };
    }
    match &sync.problem {
        Some(SyncProblem::Unreachable) => "not reachable".to_owned(),
        Some(SyncProblem::Interrupted) => "sync interrupted".to_owned(),
        Some(SyncProblem::LibraryNotOpen) => "library not open there".to_owned(),
        Some(SyncProblem::ClockAhead) => "a clock is ahead: check the dates".to_owned(),
        Some(SyncProblem::Failed(message)) => format!("sync failed: {message}"),
        None if sync.last_synced_at_ms.is_some() => "up to date".to_owned(),
        None => "not synced yet".to_owned(),
    }
}
