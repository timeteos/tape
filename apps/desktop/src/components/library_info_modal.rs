use gpui::prelude::*;
use gpui::{Context, div, px};

use tape_app::AppCommand;

use crate::root::TapeRoot;
use crate::theme::theme;

impl TapeRoot {
    pub(crate) fn open_settings_modal(&mut self) {
        self.close_search_modal();
        self.library_setup_modal = None;
        self.close_library_info_modal();
        self.is_settings_modal_open = true;
    }

    pub(crate) fn close_settings_modal(&mut self) {
        self.is_settings_modal_open = false;
    }

    pub(crate) fn open_library_info_modal(&mut self) {
        self.close_search_modal();
        self.library_setup_modal = None;
        self.is_settings_modal_open = false;
        self.is_library_info_modal_open = true;
    }

    pub(crate) fn close_library_info_modal(&mut self) {
        self.is_library_info_modal_open = false;
    }

    pub(crate) fn render_settings_modal(&self, cx: &mut Context<Self>) -> gpui::AnyElement {
        if !self.is_settings_modal_open {
            return div().into_any_element();
        }

        self.render_header_modal(
            "settings-modal",
            "Settings",
            vec![
                div()
                    .text_color(theme().text_muted)
                    .child("Settings will live here.")
                    .into_any_element(),
            ],
            cx.listener(|this, _, _, cx| {
                this.close_settings_modal();
                cx.notify();
            }),
        )
    }

    pub(crate) fn render_library_info_modal(&self, cx: &mut Context<Self>) -> gpui::AnyElement {
        if !self.is_library_info_modal_open {
            return div().into_any_element();
        }

        let info = &self.library_info_view;
        let mut rows = vec![
            self.render_library_info_row("Device name", info.device_name.clone()),
            self.render_library_info_row("Device ID", info.device_id.clone()),
            self.render_library_info_row("Database path", info.database_path.display().to_string()),
            self.render_library_info_row("Files path", info.files_path.display().to_string()),
        ];
        rows.extend(self.render_devices_section(cx));
        rows.extend(self.render_downloads_section(cx));

        self.render_header_modal(
            "library-info-modal",
            info.library_name.clone(),
            rows,
            cx.listener(|this, _, _, cx| {
                this.close_library_info_modal();
                cx.notify();
            }),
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
        div()
            .id(id)
            .absolute()
            .top_0()
            .left_0()
            .right_0()
            .bottom_0()
            .child(
                div()
                    .absolute()
                    .top_0()
                    .left_0()
                    .right_0()
                    .bottom_0()
                    .bg(t.bg_overlay),
            )
            .child(
                div()
                    .size_full()
                    .flex()
                    .justify_center()
                    .items_center()
                    .child(
                        div()
                            .w(px(520.))
                            .px_4()
                            .py_4()
                            .bg(t.bg_surface)
                            .border_1()
                            .border_color(t.border_modal)
                            .rounded_xl()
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
                            ))),
                    ),
            )
            .into_any_element()
    }

    /// The members of the library, and adding one with a pairing code.
    fn render_devices_section(&self, cx: &mut Context<Self>) -> Vec<gpui::AnyElement> {
        let t = theme();
        let info = &self.library_info_view;
        let mut children = vec![
            div()
                .pt_2()
                .font_weight(gpui::FontWeight::SEMIBOLD)
                .child("Devices")
                .into_any_element(),
        ];
        for device in &info.devices {
            let status = if device.this_device {
                "this device".to_owned()
            } else {
                sync_status(&device.sync)
            };
            let mut row = div()
                .id(gpui::SharedString::from(format!("device-{}", device.id)))
                .flex()
                .items_center()
                .gap_3()
                .child(
                    div()
                        .flex_1()
                        .text_color(t.text_primary)
                        .child(device.name.clone()),
                )
                .child(div().text_sm().text_color(t.text_muted).child(status));
            if !device.this_device {
                let device_id = device.id.clone();
                row = row.child(Self::header_button(
                    "remove-device",
                    "Remove",
                    false,
                    cx.listener(move |this, _, _, cx| {
                        this.dispatch(AppCommand::RemoveDevice {
                            device_id: device_id.clone(),
                        });
                        cx.notify();
                    }),
                ));
            }
            children.push(row.into_any_element());
        }
        if let Some(code) = &info.invitation_code {
            children.push(
                div()
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap_2()
                    .py_3()
                    .child(
                        div()
                            .text_3xl()
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .child(code.clone()),
                    )
                    .child(div().text_sm().text_color(t.text_muted).child(
                        "On the other device, choose \"Join a library\" and type this code. \
                         It works once, for 5 minutes, on this network.",
                    ))
                    .child(Self::header_button(
                        "cancel-invitation",
                        "Cancel",
                        false,
                        cx.listener(|this, _, _, cx| {
                            this.dispatch(AppCommand::CancelInvitation);
                            cx.notify();
                        }),
                    ))
                    .into_any_element(),
            );
        } else {
            children.push(
                div()
                    .flex()
                    .child(Self::header_button(
                        "invite-device",
                        "Add a device",
                        false,
                        cx.listener(|this, _, _, cx| {
                            this.dispatch(AppCommand::InviteDevice);
                            cx.notify();
                        }),
                    ))
                    .into_any_element(),
            );
        }
        if let Some(message) = &info.devices_message {
            children.push(
                div()
                    .text_sm()
                    .text_color(t.text_muted)
                    .child(message.clone())
                    .into_any_element(),
            );
        }
        children
    }

    /// Downloading the files of the whole library from the other devices.
    /// (Albums and tags: `AppCommand::Download`, not in the UI yet.)
    fn render_downloads_section(&self, cx: &mut Context<Self>) -> Vec<gpui::AnyElement> {
        let t = theme();
        let downloads = &self.library_info_view.downloads;
        let busy = downloads.waiting + downloads.running > 0;
        let total = downloads.done + downloads.failed + downloads.waiting + downloads.running;
        let status = if busy {
            format!(
                "Downloading: {} of {} files, {} of {} MB",
                downloads.done,
                total,
                downloads.bytes_done >> 20,
                downloads.bytes_total >> 20
            )
        } else if total > 0 {
            let mut status = format!("Downloaded {} files", downloads.done);
            if downloads.failed > 0 {
                status.push_str(&format!(", {} failed", downloads.failed));
                if let Some(reason) = downloads.failures.last() {
                    status.push_str(&format!(" ({reason})"));
                }
            }
            status
        } else {
            downloads.message.clone().unwrap_or_default()
        };
        let (id, label, command): (&'static str, &'static str, fn() -> AppCommand) = if busy {
            ("cancel-downloads", "Cancel", || AppCommand::CancelDownloads)
        } else {
            ("download-library", "Download all files", || {
                AppCommand::Download(tape_app::DownloadScope::Library)
            })
        };
        vec![
            div()
                .pt_2()
                .font_weight(gpui::FontWeight::SEMIBOLD)
                .child("Files")
                .into_any_element(),
            div()
                .flex()
                .items_center()
                .gap_3()
                .child(Self::header_button(
                    id,
                    label,
                    false,
                    cx.listener(move |this, _, _, cx| {
                        this.dispatch(command());
                        cx.notify();
                    }),
                ))
                .child(div().text_sm().text_color(t.text_muted).child(status))
                .into_any_element(),
        ]
    }

    fn render_library_info_row(&self, label: &'static str, value: String) -> gpui::AnyElement {
        let t = theme();
        div()
            .flex()
            .gap_3()
            .items_start()
            .child(
                div()
                    .w(px(120.))
                    .flex_none()
                    .text_color(t.text_muted)
                    .child(label),
            )
            .child(div().flex_1().text_color(t.text_primary).child(value))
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
