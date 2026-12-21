//! Settings: one modal for the open library (its settings on this device,
//! and what it was listened to) and for the device's own settings, in pages
//! listed in a sidebar grouped by what they apply to (the library, this
//! computer, Tape). The gear, Ctrl/Cmd+, and the macOS app menu open it on
//! its first page. Without a library (onboarding), only the device's pages
//! and Storage show.
//!
//! The library's pages are in `library.rs`, About in `about.rs`, Listening
//! in `listening_stats.rs` and Ranking in `ranking.rs`.

use gpui::prelude::*;
use gpui::{Context, ElementId, FontWeight, PathPromptOptions, SharedString, Window, div, px};
use std::path::PathBuf;
use tape_app::{
    AppCommand, DeviceCommand, DeviceSettingsChange, NotificationCommand, NotificationPermission,
    OnboardingCommand, RailSide, RowDensity, TapeMode, TextSize, ThemeChoice, TrackColumn,
};

use crate::components::selectable_text::selectable_text;
use crate::components::sidebar_modal::{
    nav_heading, nav_item, nav_spacer, page_title, scroll_page, sidebar_modal,
};
use crate::components::ui::{
    OnClick, card, checkbox, dialog_footer, dialog_header, h_flex, modal_layer, muted_text,
    primary_button, secondary_button, segmented, toggle_chip, v_flex,
};
use crate::files_dir;
use crate::icons::Icon;
use crate::root::{Overlay, Surface, TapeRoot};
use crate::theme::theme;

mod about;
mod library;

pub(crate) use about::TelemetryPreview;

/// A page of the Settings modal.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum SettingsPage {
    /// The library's devices, syncing and leaving it.
    Devices,
    /// What the library keeps on this device: automatic downloads, its files,
    /// the files folder and the export.
    Storage,
    /// What the library was listened to, on every device.
    Listening,
    /// The library's tracks ranked by duels.
    Ranking,
    Appearance,
    Browsing,
    Playback,
    Notifications,
    /// Updates, reporting a problem and usage statistics.
    About,
}

impl SettingsPage {
    fn label(self) -> &'static str {
        match self {
            Self::Devices => "Devices & sync",
            Self::Storage => "Storage",
            Self::Listening => "Listening",
            Self::Ranking => "Ranking",
            Self::Appearance => "Appearance",
            Self::Browsing => "Browsing",
            Self::Playback => "Playback",
            Self::Notifications => "Notifications",
            Self::About => "About Tape",
        }
    }

    fn icon(self) -> Icon {
        match self {
            Self::Devices => Icon::MonitorSmartphone,
            Self::Storage => Icon::TrayDown,
            Self::Listening => Icon::ChartBar,
            Self::Ranking => Icon::Trophy,
            Self::Appearance => Icon::Contrast,
            Self::Browsing => Icon::Sliders,
            Self::Playback => Icon::AudioOn,
            Self::Notifications => Icon::MessageLines,
            Self::About => Icon::CircleInfo,
        }
    }
}

impl TapeRoot {
    /// Opens Settings on its first page.
    pub(crate) fn open_settings_modal(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !matches!(self.app_mode, TapeMode::App | TapeMode::Onboarding)
            || !self.can_replace_editor(cx)
        {
            return;
        }
        let library = self.app_mode == TapeMode::App;
        let page = if library {
            SettingsPage::Devices
        } else {
            SettingsPage::Appearance
        };
        self.open_overlay(Overlay::Settings(page), window, cx);
        self.page_scroll.reset();
        self.leave_armed_at = None;
        self.request_page(page);
        if library {
            self.dispatch(AppCommand::Notifications(
                NotificationCommand::RefreshNotificationPermission,
            ));
            self.dispatch(AppCommand::Devices(DeviceCommand::RefreshDeviceName));
        }
    }

    fn show_settings_page(&mut self, page: SettingsPage, cx: &mut Context<Self>) {
        let shown = self
            .overlays
            .iter_mut()
            .rev()
            .find_map(|overlay| match overlay {
                Overlay::Settings(shown) => Some(shown),
                _ => None,
            });
        let Some(shown) = shown.filter(|shown| **shown != page) else {
            return;
        };
        let left = std::mem::replace(shown, page);
        if left == SettingsPage::Ranking && page != SettingsPage::Ranking {
            self.stop_duel_preview();
        }
        self.page_scroll.reset();
        self.leave_armed_at = None;
        self.request_page(page);
        self.surfaces.notify(Surface::Overlay, cx);
    }

    /// Asks for what a page shows that is read only when shown.
    fn request_page(&mut self, page: SettingsPage) {
        match page {
            SettingsPage::Listening => self.request_listening_stats(self.stats_range),
            SettingsPage::Ranking => self.request_ranking(),
            _ => {}
        }
    }

    pub(crate) fn render_settings_modal(
        &self,
        page: SettingsPage,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        let library = self.app_mode == TapeMode::App;
        let item = |page: SettingsPage, selected: SettingsPage, cx: &mut Context<Self>| {
            nav_item(
                ("settings-page", page as usize),
                page.label(),
                page.icon(),
                page == selected,
                Box::new(cx.listener(move |this, _, _, cx| this.show_settings_page(page, cx))),
            )
        };
        let mut sidebar = Vec::new();
        if library {
            sidebar.push(nav_heading(self.library_info_view.library_name.clone()));
            sidebar.push(item(SettingsPage::Devices, page, cx));
            sidebar.push(item(SettingsPage::Storage, page, cx));
            sidebar.push(item(SettingsPage::Listening, page, cx));
            sidebar.push(item(SettingsPage::Ranking, page, cx));
        }
        sidebar.push(nav_heading("This computer"));
        for device_page in [
            SettingsPage::Appearance,
            SettingsPage::Browsing,
            SettingsPage::Playback,
            SettingsPage::Notifications,
        ] {
            sidebar.push(item(device_page, page, cx));
        }
        if !library {
            sidebar.push(item(SettingsPage::Storage, page, cx));
        }
        sidebar.push(nav_spacer());
        sidebar.push(item(SettingsPage::About, page, cx));

        let scrolled = |content| {
            scroll_page(
                "settings-page",
                &self.page_scroll,
                self.surfaces.id(Surface::Overlay),
                content,
            )
        };
        let content = match page {
            SettingsPage::Devices => scrolled(self.devices_page(cx)),
            SettingsPage::Storage => scrolled(self.storage_page(cx)),
            SettingsPage::Listening => scrolled(self.render_listening_stats(cx)),
            // The ranking is a list that scrolls itself.
            SettingsPage::Ranking => div()
                .size_full()
                .flex()
                .flex_col()
                .child(self.render_ranking_section(cx))
                .into_any_element(),
            SettingsPage::Appearance => scrolled(self.appearance_page(cx)),
            SettingsPage::Browsing => scrolled(self.browsing_page(cx)),
            SettingsPage::Playback => scrolled(self.playback_page(cx)),
            SettingsPage::Notifications => scrolled(self.notifications_page(cx)),
            SettingsPage::About => scrolled(self.about_page(cx)),
        };
        sidebar_modal("settings-modal", "Settings", sidebar, content, || {
            Box::new(cx.listener(|this, _, window, cx| this.close_overlay(window, cx)))
        })
    }

    fn appearance_page(&self, cx: &mut Context<Self>) -> gpui::AnyElement {
        let settings = &self.settings;
        page(
            "Appearance",
            ON_THIS_COMPUTER,
            [section(
                None,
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
            )],
        )
    }

    fn browsing_page(&self, cx: &mut Context<Self>) -> gpui::AnyElement {
        let settings = &self.settings;
        page(
            "Browsing",
            ON_THIS_COMPUTER,
            [section(
                None,
                [
                    stacked_row(
                        "Track columns",
                        Some("Shown in the track list, in this order"),
                        None,
                        self.track_column_settings(cx),
                    ),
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
                        Some("Instead of in place of the list".into()),
                        settings.side_panel,
                        Box::new(cx.listener(|this, _, _, _| {
                            let enabled = !this.settings.side_panel;
                            this.update_settings(DeviceSettingsChange::SetSidePanel(enabled));
                        })),
                    ),
                    check_row(
                        "player-file-info",
                        "File info in the player",
                        Some("Format, sample rate and bit rate of the track playing".into()),
                        settings.player_file_info,
                        Box::new(cx.listener(|this, _, _, _| {
                            let shown = !this.settings.player_file_info;
                            this.update_settings(DeviceSettingsChange::SetPlayerFileInfo(shown));
                        })),
                    ),
                ],
            )],
        )
    }

    fn playback_page(&self, cx: &mut Context<Self>) -> gpui::AnyElement {
        page(
            "Playback",
            ON_THIS_COMPUTER,
            [section(
                None,
                [check_row(
                    "volume-normalization",
                    "Normalize volume",
                    Some("Plays loud albums quieter, so every album sounds about as loud.".into()),
                    self.settings.volume_normalization,
                    Box::new(cx.listener(|this, _, _, _| {
                        let on = !this.settings.volume_normalization;
                        this.update_settings(DeviceSettingsChange::SetVolumeNormalization(on));
                    })),
                )],
            )],
        )
    }

    pub(crate) fn update_settings(&mut self, change: DeviceSettingsChange) {
        if self.app_mode == TapeMode::Onboarding {
            self.dispatch_onboarding(OnboardingCommand::UpdateDeviceSettings(change));
        } else {
            self.dispatch(AppCommand::UpdateDeviceSettings(change));
        }
    }

    /// One choice among a few, as a segmented strip.
    fn setting_choices<T: Copy + PartialEq + 'static>(
        &self,
        selected: T,
        choices: impl IntoIterator<Item = (impl Into<SharedString>, T)>,
        set: fn(T) -> DeviceSettingsChange,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        segmented(choices.into_iter().map(|(label, value)| {
            let label = label.into();
            (
                ElementId::Name(label.clone()),
                label,
                value == selected,
                Box::new(cx.listener(move |this, _, _, _| {
                    this.update_settings(set(value));
                })) as OnClick,
            )
        }))
    }

    /// The columns shown, in their order in the list, each on or off.
    fn track_column_settings(&self, cx: &mut Context<Self>) -> gpui::AnyElement {
        let columns = self.settings.columns;
        let options = [
            ("Number", TrackColumn::Number, columns.number),
            ("Artist", TrackColumn::Artist, columns.artist),
            ("Album", TrackColumn::Album, columns.album),
            ("Album year", TrackColumn::Year, columns.year),
            ("Listens", TrackColumn::Listens, columns.listens),
            ("Elo", TrackColumn::Elo, columns.elo),
            ("File size", TrackColumn::Size, columns.size),
            ("Duration", TrackColumn::Duration, columns.duration),
        ];
        toggle_chips(options.map(|(label, column, visible)| {
            toggle_chip(
                label,
                label,
                None,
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

    /// Where every library's downloaded files go on this device.
    fn files_dir_row(&self, cx: &mut Context<Self>) -> gpui::AnyElement {
        let current = self.files_dir.current.display().to_string();
        let description = if self.files_dir.overridden_by_cli {
            format!("{current} (overridden by --db)")
        } else {
            format!("{current} · for every library on this computer")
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
        row("Files folder", Some(description.as_str()), control)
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

    fn notifications_page(&self, cx: &mut Context<Self>) -> gpui::AnyElement {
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
                let on = !this.settings.notifications.download_errors;
                this.update_settings(DeviceSettingsChange::SetDownloadErrorNotifications(on));
            })),
        ));
        rows.push(check_row(
            "track-changes",
            "Track changes",
            Some("While Tape is not the front window".into()),
            preferences.now_playing,
            Box::new(cx.listener(|this, _, _, _| {
                let on = !this.settings.notifications.now_playing;
                this.update_settings(DeviceSettingsChange::SetNowPlayingNotifications(on));
            })),
        ));
        page("Notifications", ON_THIS_COMPUTER, [section(None, rows)])
    }
}

/// What the device's pages apply to.
const ON_THIS_COMPUTER: &str = "This computer, every library";

/// A page: its title, what it applies to, then its sections.
fn page(
    title: &'static str,
    scope: impl Into<SharedString>,
    sections: impl IntoIterator<Item = gpui::Div>,
) -> gpui::AnyElement {
    v_flex()
        .gap_5()
        .child(page_title(title, scope))
        .children(sections)
        .into_any_element()
}

/// A group of rows, one line between each, under its title if it has one.
fn section(
    title: Option<&'static str>,
    rows: impl IntoIterator<Item = gpui::AnyElement>,
) -> gpui::Div {
    let t = theme();
    v_flex()
        .gap_1p5()
        .children(title.map(|title| {
            div()
                .px(px(4.))
                .text_xs()
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(t.text_muted)
                .child(title)
        }))
        .child(
            v_flex()
                .rounded_md()
                .border_1()
                .border_color(t.border)
                .bg(t.bg_base)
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
        .child(div().flex_none().max_w(px(340.)).child(control))
        .into_any_element()
}

/// A setting that is on or off: the whole row toggles it.
fn check_row(
    id: &'static str,
    label: &'static str,
    description: Option<SharedString>,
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
        .child(label_block(label, description))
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

/// Things to turn on or off side by side, from the left, wrapping.
fn toggle_chips(chips: impl IntoIterator<Item = gpui::AnyElement>) -> gpui::AnyElement {
    h_flex()
        .flex_wrap()
        .gap(px(6.))
        .children(chips)
        .into_any_element()
}

/// A setting whose control is too wide to sit beside it: its name (and
/// `aside`, at the right) above, the control below on the whole width.
fn stacked_row(
    label: &'static str,
    description: Option<&str>,
    aside: Option<SharedString>,
    control: gpui::AnyElement,
) -> gpui::AnyElement {
    v_flex()
        .gap_2p5()
        .px(px(12.))
        .py(px(10.))
        .child(
            h_flex()
                .gap_4()
                .child(label_block(
                    label,
                    description.map(|text| text.to_owned().into()),
                ))
                .children(aside.map(|aside| {
                    div()
                        .flex_none()
                        .text_sm()
                        .text_color(theme().text_secondary)
                        .child(aside)
                })),
        )
        .child(control)
        .into_any_element()
}
