//! The open library's pages of Settings: its devices, syncing and leaving
//! it (Devices & sync), and what it keeps on this device (Storage).

use std::time::{Duration, Instant};

use chrono::{DateTime, Datelike, Local};
use gpui::prelude::*;
use gpui::{Context, SharedString, div, px, rems};

use tape_app::{
    AppCommand, AutoDownload, DeviceCommand, DevicePlatform, DeviceSettingsChange, DownloadScope,
    FileCommand, Reachability, SyncState, TapeMode,
};

use super::{SettingsPage, check_row, page, row, section, stacked_row, toggle_chips};
use crate::components::selectable_text::selectable_text;
use crate::components::sidebar_modal::section_title;
use crate::components::ui::{
    OnClick, h_flex, icon, link_button, mono, muted_text, primary_button, secondary_button,
    toggle_chip, v_flex, warning_note,
};
use crate::helpers::format_bytes;
use crate::icons::Icon;
use crate::root::TapeRoot;
use crate::theme::theme;

/// A second click on "Leave library" counts only this long after the first,
/// so that a double click does not skip the warning.
const LEAVE_CONFIRM_DELAY: Duration = Duration::from_millis(600);

/// The free space automatic downloads can leave.
const MARGINS: [(&str, u64); 5] = [
    ("1 GB", 1_000_000_000),
    ("2 GB", 2_000_000_000),
    ("5 GB", 5_000_000_000),
    ("10 GB", 10_000_000_000),
    ("20 GB", 20_000_000_000),
];

impl TapeRoot {
    pub(super) fn devices_page(&self, cx: &mut Context<Self>) -> gpui::AnyElement {
        v_flex()
            .gap_5()
            .child(super::super::sidebar_modal::page_title(
                SettingsPage::Devices.label(),
                format!(
                    "Shared by every device in {}",
                    self.library_info_view.library_name
                ),
            ))
            .child(self.devices_section(cx))
            .child(self.leave_section(cx))
            .into_any_element()
    }

    /// What this device keeps of the library by itself, its files, where
    /// they go and the export. Without a library: the files folder and the
    /// free space to leave.
    pub(super) fn storage_page(&self, cx: &mut Context<Self>) -> gpui::AnyElement {
        let library = self.app_mode == TapeMode::App;
        let margin = self.settings.auto_download_margin_bytes;
        let margin_row = row(
            "Free space to leave",
            Some("Automatic downloads stop before less is left"),
            self.setting_choices(
                margin,
                MARGINS,
                DeviceSettingsChange::SetAutoDownloadMargin,
                cx,
            ),
        );
        let mut sections = Vec::new();
        let scope = if library {
            let choice = self
                .settings
                .auto_downloads
                .get(&self.library_info_view.library_id);
            let whole_library = choice == Some(&AutoDownload::All);
            let mut rows = vec![check_row(
                "auto-download-library",
                "Keep the whole library",
                Some(
                    format!(
                        "Download every track to this computer · {}",
                        format_bytes(self.tags_view.library_files.bytes)
                    )
                    .into(),
                ),
                whole_library,
                Box::new(cx.listener(move |this, _, _, _| {
                    this.dispatch(AppCommand::Files(FileCommand::SetAutoDownloadLibrary {
                        keep: !whole_library,
                    }));
                })),
            )];
            if !whole_library {
                rows.push(stacked_row(
                    "Keep these tags",
                    Some("Their tracks download to this computer"),
                    self.tags_view
                        .kept_files
                        .map(|kept| format!("{} kept", format_bytes(kept.bytes)).into()),
                    self.auto_download_tags(choice, cx),
                ));
            }
            rows.push(margin_row);
            sections.push(section(Some("Automatic downloads"), rows).children(
                self.downloads_view.auto_download_stopped.map(|bytes| {
                    warning_note(format!(
                        "Stopped: {} more would leave less than {} free.",
                        format_bytes(bytes),
                        format_bytes(margin)
                    ))
                }),
            ));
            sections.push(
                section(
                    Some("Files"),
                    self.library_files_row(cx)
                        .into_iter()
                        .chain([self.files_dir_row(cx)])
                        .chain(self.export_row(cx)),
                )
                .children(
                    self.downloads_view
                        .message
                        .clone()
                        .map(|message| muted_text("files-message", message).w_full()),
                )
                .children(self.export.as_ref().map(|export| export.render()))
                .children(self.files_dir_error.clone().map(warning_note)),
            );
            format!(
                "What {} keeps on this computer",
                self.library_info_view.library_name
            )
        } else {
            sections.push(
                section(None, [self.files_dir_row(cx), margin_row])
                    .children(self.files_dir_error.clone().map(warning_note)),
            );
            "This computer, every library".to_owned()
        };
        page(SettingsPage::Storage.label(), scope, sections)
    }

    /// The tags whose tracks this device keeps, each a chip on or off.
    fn auto_download_tags(
        &self,
        choice: Option<&AutoDownload>,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        let tags = &self.tags_view.tags;
        if tags.is_empty() {
            return muted_text("auto-download-empty", "No tags yet.").into_any_element();
        }
        let mut tags = tags.iter().collect::<Vec<_>>();
        tags.sort_by_cached_key(|tag| tag.name.to_lowercase());
        toggle_chips(tags.into_iter().map(|tag| {
            let id = tag.id.clone();
            let keep = choice.is_some_and(|choice| choice.keeps_tag(&id));
            toggle_chip(
                // Its own id: a tag may be named like another chip.
                SharedString::from(id.0.clone()),
                tag.name.clone(),
                Some(format_bytes(tag.files.bytes).into()),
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

    /// How many of the library's tracks this device has, with downloading,
    /// cancelling or removing them all; nothing while the library is empty.
    fn library_files_row(&self, cx: &mut Context<Self>) -> Option<gpui::AnyElement> {
        let files = self.render_collection_files(
            "library-files",
            DownloadScope::Library,
            "this library's files".to_owned(),
            &self.tags_view.library_files,
            cx,
        )?;
        Some(row("Tracks on this computer", None, files))
    }

    /// Copying the library's tracks out, for a device with an importer
    /// (ADR 0006): exporting needs it, as importing does.
    fn export_row(&self, cx: &mut Context<Self>) -> Option<gpui::AnyElement> {
        use crate::components::library_export::Export;
        if !self.status_view.can_import {
            return None;
        }
        let running = matches!(self.export, Some(Export::Choosing | Export::Running(..)));
        Some(row(
            "Export",
            Some("Copy the library's tracks to a folder, with their tags"),
            secondary_button(
                "export-library",
                if running { "Exporting…" } else { "Export…" },
                (!running).then(|| {
                    Box::new(cx.listener(|this, _, _, cx| this.export_library(cx))) as OnClick
                }),
            ),
        ))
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

    /// The members of the library, manual sync, and adding one with a pairing code.
    fn devices_section(&self, cx: &mut Context<Self>) -> gpui::AnyElement {
        let t = theme();
        let info = &self.library_info_view;
        let sync_now = secondary_button(
            "sync-devices",
            "Sync now",
            Some(Box::new(cx.listener(|this, _, _, cx| {
                this.dispatch(AppCommand::Devices(DeviceCommand::SyncNow));
                cx.notify();
            }))),
        );
        let add_device = primary_button(
            "invite-device",
            "Add a device",
            info.invitation_code.is_none().then(|| {
                Box::new(cx.listener(|this, _, _, cx| {
                    this.dispatch(AppCommand::Devices(DeviceCommand::InviteDevice));
                    cx.notify();
                })) as OnClick
            }),
        );
        let actions = Some(
            h_flex()
                .gap_2()
                .when(info.syncing, |row| {
                    row.child(muted_text("syncing-indicator", "Syncing…"))
                })
                .child(sync_now)
                .child(add_device)
                .into_any_element(),
        );
        let mut section = v_flex().gap_2().child(section_title("Devices", actions));
        if let Some(code) = &info.invitation_code {
            section = section.child(
                v_flex()
                    .px(px(12.))
                    .py(px(12.))
                    .bg(t.bg_input)
                    .border_1()
                    .border_color(t.border_input)
                    .rounded_sm()
                    .items_center()
                    .gap_2()
                    .child(
                        mono(div())
                            .text_3xl()
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .text_color(t.text_primary)
                            .child(selectable_text("invitation-code", code.clone())),
                    )
                    .child(
                        muted_text(
                            "invitation-help",
                            "On the other device, choose \"Join a library\" and type this \
                             code. It works once, for 5 minutes, on this network.",
                        )
                        .text_center(),
                    )
                    .child(secondary_button(
                        "cancel-invitation",
                        "Cancel",
                        Some(Box::new(cx.listener(|this, _, _, cx| {
                            this.dispatch(AppCommand::Devices(DeviceCommand::CancelInvitation));
                            cx.notify();
                        }))),
                    )),
            );
        }
        let mut list = v_flex();
        for (index, device) in info.devices.iter().enumerate() {
            let (glyph, platform) = match device.platform {
                Some(DevicePlatform::Linux) => (Icon::OsLinux, "Computer · Linux"),
                Some(DevicePlatform::MacOs) => (Icon::OsApple, "Computer · macOS"),
                Some(DevicePlatform::Windows) => (Icon::OsWindows, "Computer · Windows"),
                Some(DevicePlatform::Android) => (Icon::OsAndroid, "Phone · Android"),
                Some(DevicePlatform::Ios) => (Icon::OsApple, "Phone · iOS"),
                None => (Icon::MonitorSmartphone, "Unknown device"),
            };
            let (subtitle, subtitle_color) = match (device.this_device, &device.sync.state) {
                (true, _) => (format!("{platform} · This device"), t.text_muted),
                (false, SyncState::Error(message)) => (message.clone(), t.text_error),
                (false, _) => (platform.to_owned(), t.text_muted),
            };
            let dot = div().flex_none().size(px(7.)).rounded_full();
            let dot = match (device.this_device, device.sync.reachability) {
                (true, _) => dot,
                (false, Reachability::Reachable) => dot.bg(t.success),
                (false, Reachability::Unreachable) => dot.bg(t.warning),
                (false, Reachability::Failing) => dot.bg(t.text_error),
            };
            let mut row =
                h_flex()
                    .w_full()
                    .py(px(8.))
                    .gap_2()
                    .when(index > 0, |row| row.border_t_1().border_color(t.border))
                    .child(dot)
                    .child(icon(glyph, 20., t.icon_muted))
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .gap(px(2.))
                            .child(div().truncate().text_sm().text_color(t.text_primary).child(
                                selectable_text(("device-name", index), device.name.clone()),
                            ))
                            .child(
                                div()
                                    .truncate()
                                    .text_xs()
                                    .text_color(subtitle_color)
                                    .child(selectable_text(("device-status", index), subtitle)),
                            ),
                    );
            if !device.this_device {
                row = row.child(sync_status(&device.sync.state));
                let device_id = device.id.clone();
                row = row.child(link_button(
                    SharedString::from(format!("remove-device-{}", device.id)),
                    "Remove",
                    Some(Box::new(cx.listener(move |this, _, _, cx| {
                        this.dispatch(AppCommand::Devices(DeviceCommand::RemoveDevice {
                            device_id: device_id.clone(),
                        }));
                        cx.notify();
                    }))),
                ));
            }
            list = list.child(row);
        }
        section = section.child(list);
        if let Some(message) = &info.devices_message {
            section = section.child(muted_text("devices-message", message.clone()));
        }
        if let Some(error) = &self.status_view.last_error {
            section = section.child(
                div()
                    .text_xs()
                    .text_color(t.text_error)
                    .child(selectable_text("devices-error", error.to_string())),
            );
        }
        section.into_any_element()
    }

    /// Leaving the library: a first click arms the button and shows what is
    /// lost, a second one leaves.
    fn leave_section(&self, cx: &mut Context<Self>) -> gpui::AnyElement {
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
        let button = h_flex()
            .id("leave-library")
            .w_full()
            .h(px(36.))
            .flex_none()
            .rounded_sm()
            .border_1()
            .border_color(t.danger_border)
            .justify_center()
            .text_size(rems(13. / 16.))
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
        v_flex()
            .gap_2()
            .pt_4()
            .border_t_1()
            .border_color(t.border_modal)
            .child(section_title("Leave library", None))
            .when(armed, |this| {
                this.child(
                    div()
                        .text_xs()
                        .text_color(t.text_error)
                        .child(selectable_text("leave-warning", warning)),
                )
            })
            .child(button)
            .when(armed, |this| {
                this.child(div().flex().justify_center().child(link_button(
                    "cancel-leave-library",
                    "Cancel",
                    Some(Box::new(cx.listener(|this, _, _, cx| {
                        this.leave_armed_at = None;
                        cx.notify();
                    }))),
                )))
            })
            .into_any_element()
    }
}

/// Width of the sync status beside each other device.
const STATUS_WIDTH: f32 = 120.;
/// Width of the pairing progress bar.
const PAIRING_BAR_WIDTH: f32 = 80.;

/// The sync status column of another device.
fn sync_status(state: &SyncState) -> gpui::Div {
    let t = theme();
    let column = v_flex()
        .flex_none()
        .w(px(STATUS_WIDTH))
        .items_end()
        .gap(px(4.))
        .text_xs()
        .text_color(t.text_muted);
    match state {
        SyncState::Syncing => column.child("Syncing…"),
        SyncState::Pairing { percent } => column.child(format!("Pairing {percent}%")).child(
            div().w(px(PAIRING_BAR_WIDTH)).h(px(2.)).bg(t.border).child(
                div()
                    .h_full()
                    .w(px(PAIRING_BAR_WIDTH * f32::from(*percent) / 100.))
                    .bg(t.text_primary),
            ),
        ),
        SyncState::LastSynced(at_ms) => column.child(mono(div()).child(last_synced(*at_ms))),
        SyncState::Error(_) => column.text_color(t.text_error).child("Failed"),
    }
}

/// When the last sync ended: the time today, the day this year, else the date.
fn last_synced(at_ms: Option<u64>) -> String {
    let Some(when) = at_ms
        .and_then(|ms| DateTime::from_timestamp_millis(i64::try_from(ms).ok()?))
        .map(|when| when.with_timezone(&Local))
    else {
        return "never synced".to_owned();
    };
    let now = Local::now();
    let format = if when.date_naive() == now.date_naive() {
        "today %H:%M"
    } else if when.year() == now.year() {
        "%b %-d %H:%M"
    } else {
        "%Y-%m-%d"
    };
    when.format(format).to_string()
}
