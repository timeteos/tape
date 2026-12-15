//! Library information with selectable device details, paths and invitation codes.

use std::time::{Duration, Instant};

use chrono::{DateTime, Datelike, Local};
use gpui::prelude::*;
use gpui::{Context, SharedString, Window, div, px, rems};

use tape_app::{AppCommand, DeviceCommand, DevicePlatform, Reachability, SyncState};

use crate::components::library_export::Export;
use crate::components::selectable_text::selectable_text;
use crate::components::ui::{
    OnClick, dialog_header, h_flex, icon, link_button, modal_card, modal_layer, mono, muted_text,
    primary_button, secondary_button, sidebar_row, v_flex,
};
use crate::icons::Icon;
use crate::root::{Overlay, TapeRoot};
use crate::theme::theme;

/// A second click on "Leave library" counts only this long after the first,
/// so that a double click does not skip the warning.
const LEAVE_CONFIRM_DELAY: Duration = Duration::from_millis(600);

/// The section of the duel and the ranking.
pub(crate) const RANKING_SECTION: usize = 2;

impl TapeRoot {
    pub(crate) fn open_library_info_modal(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.open_overlay(Overlay::LibraryInfo, window, cx);
        self.library_section = 0;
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
            ("Devices", Icon::MonitorSmartphone),
            ("Listening", Icon::ChartBar),
            ("Ranking", Icon::Trophy),
            ("Files", Icon::FolderOpen),
            ("Leave library", Icon::LogOut),
        ]
        .into_iter()
        .enumerate()
        {
            let leave = section == 4;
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
                    if this.library_section == RANKING_SECTION && section != RANKING_SECTION {
                        this.stop_duel_preview();
                    }
                    this.library_section = section;
                    match section {
                        1 => this.request_listening_stats(this.stats_period, 0),
                        RANKING_SECTION => this.request_ranking(),
                        _ => {}
                    }
                    this.surfaces.notify(crate::root::Surface::Overlay, cx);
                })),
            );
        }
        let pane = match self.library_section {
            0 => self.render_devices_section(cx),
            1 => self.render_listening_stats(cx),
            RANKING_SECTION => self.render_ranking_section(cx),
            3 => self.render_files_section(cx),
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
                        .p(px(12.))
                        // The ranking is a list that scrolls itself.
                        .map(|pane| {
                            if self.library_section == RANKING_SECTION {
                                pane.flex().flex_col()
                            } else {
                                pane.overflow_y_scroll()
                            }
                        })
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
    pub(crate) fn modal_section_title(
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

    /// The members of the library, manual sync, and adding one with a pairing code.
    fn render_devices_section(&self, cx: &mut Context<Self>) -> gpui::AnyElement {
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
        let mut section = v_flex()
            .px(px(10.))
            .pb(px(4.))
            .gap_2()
            .child(Self::modal_section_title("Devices", actions));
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
