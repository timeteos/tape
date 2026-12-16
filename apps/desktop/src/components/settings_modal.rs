//! Device settings with selectable descriptions and status messages.

use gpui::prelude::*;
use gpui::{Context, ElementId, FontWeight, PathPromptOptions, SharedString, Window, div, px};
use std::path::PathBuf;
use tape_app::{
    AppCommand, DeviceSettingsChange, FileCommand, NotificationCommand, NotificationPermission,
    OnboardingCommand, RailSide, RowDensity, TapeMode, TextSize, ThemeChoice, TrackColumn,
};

use crate::components::selectable_text::selectable_text;
use crate::components::ui::{
    OnClick, card, checkbox, chip, dialog_footer, dialog_header, h_flex, icon, modal_layer, mono,
    muted_text, primary_button, secondary_button, v_flex, warning_note,
};
use crate::files_dir;
use crate::helpers::format_bytes;
use crate::icons::Icon;
use crate::root::{Overlay, TapeRoot};
use crate::theme::theme;

impl TapeRoot {
    pub(crate) fn open_settings_modal(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !matches!(self.app_mode, TapeMode::App | TapeMode::Onboarding)
            || !self.can_replace_editor(cx)
        {
            return;
        }
        self.open_overlay(Overlay::Settings, window, cx);
        if self.app_mode == TapeMode::App {
            self.dispatch(AppCommand::Notifications(
                NotificationCommand::RefreshNotificationPermission,
            ));
        }
    }

    pub(crate) fn render_settings_modal(&self, cx: &mut Context<Self>) -> gpui::AnyElement {
        let settings = &self.settings;
        let appearance = section(
            "Appearance",
            [
                row(
                    "Theme",
                    None,
                    self.setting_choices(
                        settings.theme,
                        [
                            ("System", ThemeChoice::System),
                            ("Light", ThemeChoice::Light),
                            ("Dark", ThemeChoice::Dark),
                        ],
                        DeviceSettingsChange::SetTheme,
                        cx,
                    ),
                ),
                row(
                    "Text size",
                    None,
                    self.setting_choices(
                        settings.text_size,
                        [
                            ("Small", TextSize::Small),
                            ("Default", TextSize::Default),
                            ("Large", TextSize::Large),
                        ],
                        DeviceSettingsChange::SetTextSize,
                        cx,
                    ),
                ),
                row(
                    "Row density",
                    None,
                    self.setting_choices(
                        settings.row_density,
                        [
                            ("Comfortable", RowDensity::Comfortable),
                            ("Compact", RowDensity::Compact),
                        ],
                        DeviceSettingsChange::SetRowDensity,
                        cx,
                    ),
                ),
            ],
        );
        let browsing = section(
            "Browsing",
            [
                row("Track columns", None, self.track_column_settings(cx)),
                row(
                    "Scrollbar side",
                    None,
                    self.setting_choices(
                        settings.rail_side,
                        [("Left", RailSide::Left), ("Right", RailSide::Right)],
                        DeviceSettingsChange::SetRailSide,
                        cx,
                    ),
                ),
                check_row(
                    "side-panel",
                    "Albums and artists in a side panel",
                    Some("Instead of in place of the list"),
                    settings.side_panel,
                    Box::new(cx.listener(|this, _, _, _| {
                        let enabled = !this.settings.side_panel;
                        this.update_settings(DeviceSettingsChange::SetSidePanel(enabled));
                    })),
                ),
                check_row(
                    "player-file-info",
                    "File info in the player",
                    Some("Format, sample rate and bit rate of the track playing"),
                    settings.player_file_info,
                    Box::new(cx.listener(|this, _, _, _| {
                        let shown = !this.settings.player_file_info;
                        this.update_settings(DeviceSettingsChange::SetPlayerFileInfo(shown));
                    })),
                ),
            ],
        );
        let playback = section(
            "Playback",
            [check_row(
                "volume-normalization",
                "Normalize volume",
                Some("Plays loud albums quieter, so every album sounds about as loud."),
                settings.volume_normalization,
                Box::new(cx.listener(|this, _, _, _| {
                    let on = !this.settings.volume_normalization;
                    this.update_settings(DeviceSettingsChange::SetVolumeNormalization(on));
                })),
            )],
        );
        let body = card(560.)
            .child(dialog_header("Settings", None::<&str>, None))
            .child(
                v_flex()
                    .id("settings-sections")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .gap_4()
                    .child(appearance)
                    .child(browsing)
                    .child(playback)
                    .child(self.download_settings(cx))
                    .child(self.files_dir_settings(cx))
                    .child(self.notification_settings(cx))
                    .child(self.app_update_settings(cx))
                    .child(self.help_settings(cx)),
            )
            .child(dialog_footer(
                None,
                [secondary_button(
                    "close-settings",
                    "Close",
                    Some(Box::new(cx.listener(|this, _, window, cx| {
                        this.close_overlay(window, cx)
                    }))),
                )],
            ));
        modal_layer(
            "settings-modal",
            body,
            Some(Box::new(cx.listener(|this, _, window, cx| {
                this.close_overlay(window, cx);
            }))),
        )
    }

    pub(crate) fn update_settings(&mut self, change: DeviceSettingsChange) {
        if self.app_mode == TapeMode::Onboarding {
            self.dispatch_onboarding(OnboardingCommand::UpdateDeviceSettings(change));
        } else {
            self.dispatch(AppCommand::UpdateDeviceSettings(change));
        }
    }

    /// One choice among a few, as chips.
    fn setting_choices<T: Copy + PartialEq + 'static>(
        &self,
        selected: T,
        choices: impl IntoIterator<Item = (&'static str, T)>,
        set: fn(T) -> DeviceSettingsChange,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        chips(choices.into_iter().map(|(choice, value)| {
            chip(
                choice,
                choice,
                value == selected,
                Box::new(cx.listener(move |this, _, _, _| {
                    this.update_settings(set(value));
                })),
            )
        }))
    }

    /// The columns shown, each a chip on or off.
    fn track_column_settings(&self, cx: &mut Context<Self>) -> gpui::AnyElement {
        let columns = self.settings.columns;
        let options = [
            ("Number", TrackColumn::Number, columns.number),
            ("Artist", TrackColumn::Artist, columns.artist),
            ("Album", TrackColumn::Album, columns.album),
            ("Year", TrackColumn::Year, columns.year),
            ("Listens", TrackColumn::Listens, columns.listens),
            ("Duration", TrackColumn::Duration, columns.duration),
        ];
        chips(options.map(|(label, column, visible)| {
            chip(
                label,
                label,
                visible,
                Box::new(cx.listener(move |this, _, _, _| {
                    this.update_settings(DeviceSettingsChange::SetTrackColumn {
                        column,
                        visible: !visible,
                    });
                })),
            )
        }))
    }

    /// The tags whose tracks this device keeps, each a chip on or off.
    fn auto_download_tag_settings(&self, cx: &mut Context<Self>) -> gpui::AnyElement {
        let tags = &self.tags_view.tags;
        if tags.is_empty() {
            return muted_text("auto-download-empty", "No tags yet.").into_any_element();
        }
        let chosen = self
            .settings
            .auto_download_tags
            .get(&self.library_info_view.library_id);
        chips(tags.iter().map(|tag| {
            let id = tag.id.clone();
            let keep = chosen.is_some_and(|chosen| chosen.contains(&id));
            chip(
                // Its own id: a tag may be named like another chip.
                SharedString::from(id.0.clone()),
                tag.name.clone(),
                keep,
                Box::new(cx.listener(move |this, _, _, _| {
                    this.dispatch(AppCommand::Files(FileCommand::SetAutoDownloadTag {
                        tag: id.clone(),
                        keep: !keep,
                    }));
                })),
            )
        }))
    }

    /// What this device keeps, and how much free space to leave.
    fn download_settings(&self, cx: &mut Context<Self>) -> gpui::Div {
        let margin = self.settings.auto_download_margin_bytes;
        let whole_library = self
            .settings
            .auto_download_libraries
            .contains(&self.library_info_view.library_id);
        let mut rows = Vec::new();
        if self.app_mode == TapeMode::App {
            rows.push(check_row(
                "auto-download-library",
                "Keep the whole library",
                Some("Download every track to this device"),
                whole_library,
                Box::new(cx.listener(move |this, _, _, _| {
                    this.dispatch(AppCommand::Files(FileCommand::SetAutoDownloadLibrary {
                        keep: !whole_library,
                    }));
                })),
            ));
            if !whole_library {
                rows.push(row(
                    "Keep these tags",
                    Some("Their tracks download to this device"),
                    self.auto_download_tag_settings(cx),
                ));
            }
        }
        rows.push(row(
            "Free space to leave",
            Some("Downloads stop before less is left"),
            self.setting_choices(
                margin,
                [
                    ("1 GB", 1_000_000_000),
                    ("5 GB", 5_000_000_000),
                    ("10 GB", 10_000_000_000),
                    ("20 GB", 20_000_000_000),
                ],
                DeviceSettingsChange::SetAutoDownloadMargin,
                cx,
            ),
        ));
        section("Downloads", rows).children(self.downloads_view.auto_download_stopped.map(
            |bytes| {
                warning_note(format!(
                    "Stopped: {} more would leave less than {} free.",
                    format_bytes(bytes),
                    format_bytes(margin)
                ))
            },
        ))
    }

    fn files_dir_settings(&self, cx: &mut Context<Self>) -> gpui::Div {
        let current = self.files_dir.current.display().to_string();
        let description = if self.files_dir.overridden_by_cli {
            format!("{current} (overridden by --db)")
        } else {
            current
        };
        let control = if self.files_dir.overridden_by_cli {
            muted_text("files-dir-locked", "Managed externally").into_any_element()
        } else {
            let mut buttons = h_flex().gap_1p5();
            if !self.files_dir.is_default() {
                let default = self.files_dir.default.clone();
                buttons = buttons.child(secondary_button(
                    "reset-files-dir",
                    "Reset",
                    Some(Box::new(cx.listener(move |this, _, window, cx| {
                        this.request_files_dir_change(default.clone(), window, cx);
                    }))),
                ));
            }
            buttons
                .child(secondary_button(
                    "change-files-dir",
                    "Change…",
                    Some(Box::new(cx.listener(|this, _, window, cx| {
                        this.pick_files_dir(window, cx);
                    }))),
                ))
                .into_any_element()
        };
        section(
            "Files",
            [row("Files folder", Some(description.as_str()), control)],
        )
        .children(self.files_dir_error.clone().map(warning_note))
    }

    fn pick_files_dir(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.files_dir_error = None;
        let receiver = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some("Choose files folder".into()),
        });
        cx.spawn_in(window, async move |this, cx| {
            let folder = match receiver.await {
                Ok(Ok(Some(paths))) => paths.into_iter().next(),
                Ok(Err(error)) => {
                    let _ = this.update(cx, |this, cx| {
                        this.files_dir_error = Some(error.to_string());
                        cx.notify();
                    });
                    return;
                }
                _ => return,
            };
            if let Some(folder) = folder {
                let _ = this.update_in(cx, |this, window, cx| {
                    this.request_files_dir_change(folder, window, cx);
                });
            }
        })
        .detach();
    }

    fn request_files_dir_change(
        &mut self,
        target: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match files_dir::validate_target(&self.files_dir.current, &target) {
            Ok(()) => {
                self.files_dir_error = None;
                self.open_overlay(Overlay::ConfirmFilesDir(target), window, cx);
            }
            Err(error) => {
                self.files_dir_error = Some(error);
                cx.notify();
            }
        }
    }

    pub(crate) fn render_files_dir_modal(
        &self,
        target: &std::path::Path,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        let t = theme();
        let close = |cx: &mut Context<Self>| {
            Box::new(cx.listener(|this, _, window, cx| this.close_overlay(window, cx))) as OnClick
        };
        let confirmed = target.to_path_buf();
        let body = format!(
            "Move downloaded audio and artwork files to:\n{}\n\n\
             Tape will restart to apply the change.",
            target.display()
        );
        let card = card(460.)
            .child(dialog_header("Move files folder?", None::<&str>, None))
            .child(
                div()
                    .id("files-dir-confirm-body")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .text_color(t.text_muted)
                    .child(selectable_text("files-dir-confirm-text", body)),
            )
            .child(dialog_footer(
                None,
                [
                    secondary_button("files-dir-cancel", "Cancel", Some(close(cx))),
                    primary_button(
                        "files-dir-confirm",
                        "Move and restart",
                        Some(Box::new(cx.listener(move |this, _, window, cx| {
                            match this.files_dir.schedule_move(&confirmed) {
                                Ok(()) => cx.restart(),
                                Err(error) => {
                                    this.close_overlay(window, cx);
                                    this.files_dir_error = Some(error);
                                    cx.notify();
                                }
                            }
                        }))),
                    ),
                ],
            ));
        modal_layer("files-dir-modal", card, Some(close(cx)))
    }

    fn notification_settings(&self, cx: &mut Context<Self>) -> gpui::Div {
        use NotificationPermission as Permission;
        let permission = self.status_view.notification_permission;
        let status = match permission {
            Permission::Granted | Permission::NotRequired => "Allowed",
            Permission::Denied => "Disabled in system settings",
            Permission::NotDetermined => "Permission needed",
            Permission::Unsupported => "Unavailable on this system",
            Permission::Unknown => "Checking…",
        };
        let preferences = self.settings.notifications;
        let mut rows = Vec::new();
        if self.app_mode == TapeMode::App {
            let control = if permission == Permission::NotDetermined {
                secondary_button(
                    "notification-permission",
                    if self.status_view.notification_permission_pending {
                        "Waiting for permission…"
                    } else {
                        "Allow notifications"
                    },
                    Some(Box::new(cx.listener(|this, _, _, _| {
                        this.dispatch(AppCommand::Notifications(
                            NotificationCommand::RequestNotificationPermission,
                        ));
                    }))),
                )
                .into_any_element()
            } else {
                muted_text("notification-status", status).into_any_element()
            };
            rows.push(row("Permission", None, control));
        }
        rows.push(check_row(
            "download-errors",
            "Download errors",
            None,
            preferences.download_errors,
            Box::new(cx.listener(|this, _, _, _| {
                this.update_settings(DeviceSettingsChange::Notifications {
                    download_errors: Some(!this.settings.notifications.download_errors),
                    now_playing: None,
                });
            })),
        ));
        rows.push(check_row(
            "track-changes",
            "Track changes",
            Some("While Tape is not the front window"),
            preferences.now_playing,
            Box::new(cx.listener(|this, _, _, _| {
                this.update_settings(DeviceSettingsChange::Notifications {
                    download_errors: None,
                    now_playing: Some(!this.settings.notifications.now_playing),
                });
            })),
        ));
        section("Notifications", rows)
    }

    fn app_update_settings(&self, cx: &mut Context<Self>) -> gpui::Div {
        use crate::updater::{
            UpdateState, can_install_release, current_version_summary, format_release_summary,
            manual_update_note,
        };

        let current_version = current_version_summary();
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
        section("Updates", rows)
    }

    fn help_settings(&self, cx: &mut Context<Self>) -> gpui::Div {
        section(
            "Help",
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

/// A titled group of rows, one line between each.
fn section(title: &'static str, rows: impl IntoIterator<Item = gpui::AnyElement>) -> gpui::Div {
    let t = theme();
    v_flex()
        .gap_1p5()
        .child(
            div()
                .px(px(4.))
                .text_xs()
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(t.text_muted)
                .child(title),
        )
        .child(
            v_flex()
                .rounded_md()
                .border_1()
                .border_color(t.border)
                .bg(t.bg_surface)
                .children(rows.into_iter().enumerate().map(|(index, row)| {
                    div()
                        .when(index > 0, |line| line.border_t_1().border_color(t.border))
                        .child(row)
                })),
        )
}

/// A setting: its name (and what it does, when that is not plain) at the
/// left, its control at the right.
fn row(
    label: &'static str,
    description: Option<&str>,
    control: gpui::AnyElement,
) -> gpui::AnyElement {
    h_flex()
        .gap_4()
        .px(px(12.))
        .py(px(8.))
        .child(label_block(
            label,
            description.map(|text| text.to_owned().into()),
        ))
        .child(div().flex_none().max_w(px(300.)).child(control))
        .into_any_element()
}

/// A setting that is on or off: the whole row toggles it.
fn check_row(
    id: &'static str,
    label: &'static str,
    description: Option<&'static str>,
    checked: bool,
    on_click: OnClick,
) -> gpui::AnyElement {
    h_flex()
        .id(ElementId::Name(id.into()))
        .gap_4()
        .px(px(12.))
        .py(px(8.))
        .cursor_pointer()
        .hover(|style| style.bg(theme().ghost_hover))
        .child(label_block(label, description.map(SharedString::from)))
        .child(checkbox(checked))
        .on_click(on_click)
        .into_any_element()
}

fn label_block(label: &'static str, description: Option<SharedString>) -> gpui::Div {
    v_flex()
        .flex_1()
        .min_w_0()
        .gap_0p5()
        .child(div().text_sm().child(label))
        .children(
            description.map(|text| div().text_xs().text_color(theme().text_muted).child(text)),
        )
}

/// Chips side by side, wrapping to the right edge.
fn chips(chips: impl IntoIterator<Item = gpui::AnyElement>) -> gpui::AnyElement {
    h_flex()
        .flex_wrap()
        .justify_end()
        .gap_1()
        .children(chips)
        .into_any_element()
}
