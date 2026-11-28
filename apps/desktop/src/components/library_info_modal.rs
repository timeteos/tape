//! Library information with selectable device details, paths and invitation codes.

use std::time::{Duration, Instant};

use chrono::{DateTime, Local};
use gpui::prelude::*;
use gpui::{Context, SharedString, Window, div, px, rems};

use tape_app::{AppCommand, DeviceCommand, DevicePlatform};

use crate::components::library_export::Export;
use crate::components::selectable_text::selectable_text;
use crate::components::ui::{
    dialog_header, h_flex, icon, link_button, modal_card, modal_layer, muted_text, sidebar_row,
    v_flex,
};
use crate::icons::Icon;
use crate::root::{Overlay, TapeRoot};
use crate::theme::theme;

/// A second click on "Leave library" counts only this long after the first,
/// so that a double click does not skip the warning.
const LEAVE_CONFIRM_DELAY: Duration = Duration::from_millis(600);

impl TapeRoot {
    pub(crate) fn open_library_info_modal(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.open_overlay(Overlay::LibraryInfo, window, cx);
        self.library_section = 0;
        self.request_listening_stats(self.stats_period, 0);
        self.leave_armed_at = None;
        self.dispatch(AppCommand::Devices(DeviceCommand::RefreshDeviceName));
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

    pub(crate) fn render_library_info_modal(&self, cx: &mut Context<Self>) -> gpui::AnyElement {
        let t = theme();
        let mut navigation = v_flex()
            .id("library-navigation")
            .w(px(138.))
            .max_w(gpui::relative(0.4))
            .min_h_0()
            .overflow_y_scroll()
            .border_r_1()
            .border_color(t.border_modal)
            .flex_none()
            .py(px(8.))
            .gap_1();
        for (section, (label, glyph)) in [
            ("Listening", Icon::ChartBar),
            ("Devices", Icon::MonitorSmartphone),
            ("Files", Icon::FolderOpen),
            ("Leave library", Icon::LogOut),
        ]
        .into_iter()
        .enumerate()
        {
            let leave = section == 3;
            if leave {
                navigation = navigation.child(div().flex_1());
            }
            navigation = navigation.child(
                sidebar_row(
                    ("library-section", section),
                    self.library_section == section,
                    icon(glyph, 14., if leave { t.danger_text } else { t.icon_muted }),
                )
                .when(leave, |row| row.text_color(t.danger_text))
                .child(div().min_w_0().truncate().child(label))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.library_section = section;
                    if section == 0 {
                        this.request_listening_stats(this.stats_period, 0);
                    }
                    cx.notify();
                })),
            );
        }
        let pane = match self.library_section {
            0 => self.render_listening_stats(cx),
            1 => self.render_devices_section(cx),
            2 => self.render_files_section(cx),
            _ => self.render_leave_section(cx),
        };
        let card = modal_card(690.)
            .h(px(760.))
            .py(px(4.))
            .child(
                dialog_header(
                    self.library_info_view.library_name.clone(),
                    None::<&str>,
                    Some(Box::new(cx.listener(|this, _, window, cx| {
                        this.close_overlay(window, cx)
                    }))),
                )
                .px(px(10.))
                .h(px(40.)),
            )
            .child(Self::sidebar_divider())
            .child(
                div().flex().flex_1().min_h_0().child(navigation).child(
                    div()
                        .id("library-pane")
                        .flex_1()
                        .min_w_0()
                        .overflow_y_scroll()
                        .p(px(12.))
                        .child(pane),
                ),
            );

        modal_layer(
            "library-info-modal",
            card,
            Some(Box::new(cx.listener(|this, _, window, cx| {
                this.close_overlay(window, cx)
            }))),
        )
    }

    /// A section's title line: the title, and what acts on the section at
    /// its end.
    fn modal_section_title(
        title: &'static str,
        end_slot: Option<gpui::AnyElement>,
    ) -> gpui::AnyElement {
        h_flex()
            .w_full()
            .h(px(32.))
            .flex_none()
            .justify_between()
            .gap_2()
            .text_size(rems(13. / 16.))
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
            link_button(
                "invite-device",
                "Add a device",
                Some(Box::new(cx.listener(|this, _, _, cx| {
                    this.dispatch(AppCommand::Devices(DeviceCommand::InviteDevice));
                    cx.notify();
                }))),
            )
        });
        let mut section = v_flex()
            .px(px(10.))
            .pb(px(4.))
            .child(Self::modal_section_title("Devices", add));
        for (index, device) in info.devices.iter().enumerate() {
            let (glyph, platform) = match device.platform {
                Some(DevicePlatform::Linux) => (Icon::OsLinux, "Computer · Linux"),
                Some(DevicePlatform::MacOs) => (Icon::OsApple, "Computer · macOS"),
                Some(DevicePlatform::Windows) => (Icon::OsWindows, "Computer · Windows"),
                Some(DevicePlatform::Android) => (Icon::OsAndroid, "Phone · Android"),
                Some(DevicePlatform::Ios) => (Icon::OsApple, "Phone · iOS"),
                None => (Icon::MonitorSmartphone, "Unknown device"),
            };
            let (status, problem) = if device.this_device {
                ("This device".to_owned(), false)
            } else {
                sync_status(&device.sync)
            };
            let mut row =
                h_flex()
                    .w_full()
                    .py(px(5.))
                    .gap_2()
                    .child(icon(glyph, 20., t.icon_muted))
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .child(div().truncate().text_sm().text_color(t.text_primary).child(
                                selectable_text(("device-name", index), device.name.clone()),
                            ))
                            .child(
                                div()
                                    .truncate()
                                    .text_xs()
                                    .text_color(if problem { t.text_error } else { t.text_muted })
                                    .child(selectable_text(
                                        ("device-status", index),
                                        format!("{platform} · {status}"),
                                    )),
                            ),
                    );
            if !device.this_device {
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
            section = section.child(row);
        }
        if let Some(code) = &info.invitation_code {
            section = section.child(
                v_flex()
                    .mt_1()
                    .mb_1()
                    .px(px(12.))
                    .py(px(12.))
                    .bg(t.bg_input)
                    .border_1()
                    .border_color(t.border_input)
                    .rounded_sm()
                    .items_center()
                    .gap_2()
                    .child(
                        div()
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
                    .child(link_button(
                        "cancel-invitation",
                        "Cancel",
                        Some(Box::new(cx.listener(|this, _, _, cx| {
                            this.dispatch(AppCommand::Devices(DeviceCommand::CancelInvitation));
                            cx.notify();
                        }))),
                    )),
            );
        }
        if let Some(message) = &info.devices_message {
            section = section.child(muted_text("devices-message", message.clone()));
        }
        section.into_any_element()
    }

    /// The library's files on this device: downloading, cancelling or
    /// removing them all, and what came of the last request.
    fn render_files_section(&self, cx: &mut Context<Self>) -> gpui::AnyElement {
        let muted = |id: &'static str, text: String| muted_text(id, text).w_full().truncate();
        // Exporting needs the importer, as importing does (ADR 0006).
        let export = self.status_view.can_import.then(|| {
            let running = matches!(self.export, Some(Export::Choosing | Export::Running(..)));
            link_button(
                "export-library",
                if running { "Exporting…" } else { "Export…" },
                Some(Box::new(
                    cx.listener(|this, _, _, cx| this.export_library(cx)),
                )),
            )
        });
        let export_message = self.export.as_ref().map(Export::render);
        v_flex()
            .px(px(10.))
            .pb(px(4.))
            .gap_1()
            .child(Self::modal_section_title("Files", export))
            .child(muted(
                "files-path",
                self.library_info_view.files_path.display().to_string(),
            ))
            .children(self.render_collection_files(
                "library-files",
                tape_app::DownloadScope::Library,
                "this library's files".to_owned(),
                &self.tags_view.library_files,
                cx,
            ))
            .children(
                self.downloads_view
                    .message
                    .clone()
                    .map(|message| muted("files-message", message)),
            )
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
            .px(px(10.))
            .py(px(8.))
            .gap_2()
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

/// One line about syncing with a device.
fn sync_status(sync: &tape_app::DeviceSyncViewModel) -> (String, bool) {
    use tape_app::SyncProblem;
    if let Some(progress) = sync.progress {
        let label = if progress.to_send > 0 {
            format!("sending {}/{}", progress.sent, progress.to_send)
        } else if progress.to_receive > 0 {
            format!("receiving {}/{}", progress.received, progress.to_receive)
        } else {
            "syncing".to_owned()
        };
        return (label, false);
    }
    let label = match &sync.problem {
        Some(SyncProblem::Unreachable) => "not reachable".to_owned(),
        Some(SyncProblem::Interrupted) => "sync interrupted".to_owned(),
        Some(SyncProblem::LibraryNotOpen) => "library not open there".to_owned(),
        Some(SyncProblem::ClockAhead) => "a clock is ahead: check the dates".to_owned(),
        Some(SyncProblem::Failed(message)) => format!("sync failed: {message}"),
        None => sync
            .last_synced_at_ms
            .and_then(|ms| DateTime::from_timestamp_millis(i64::try_from(ms).ok()?))
            .map_or_else(
                || "Never synced".to_owned(),
                |when| {
                    let now = Local::now();
                    let elapsed = now.signed_duration_since(when);
                    let relative = match elapsed.num_minutes() {
                        ..=0 => "just now".to_owned(),
                        minutes @ 1..=59 => format!("{minutes} min ago"),
                        _ if elapsed.num_hours() < 24 => format!("{} h ago", elapsed.num_hours()),
                        _ if elapsed.num_days() == 1 => "1 day ago".to_owned(),
                        _ if elapsed.num_days() < 7 => format!("{} days ago", elapsed.num_days()),
                        _ => {
                            return format!(
                                "Synced on {}",
                                when.with_timezone(&Local).format("%Y-%m-%d")
                            );
                        }
                    };
                    format!("Synced {relative}")
                },
            ),
    };
    (label, sync.problem.is_some())
}
