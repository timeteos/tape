//! Device settings with selectable descriptions and status messages.

use gpui::prelude::*;
use gpui::{Context, ElementId, FontWeight, SharedString, Window, div, px};
use tape_app::{
    AppCommand, DeviceSettingsChange, FileCommand, NotificationCommand, NotificationPermission,
    OnboardingCommand, RailSide, RowDensity, TapeMode, TextSize, ThemeChoice, TrackColumn,
};

use crate::components::ui::{
    OnClick, card, checkbox, chip, dialog_footer, dialog_header, field_label, h_flex, modal_layer,
    muted_text, secondary_button, v_flex, warning_note,
};
use crate::helpers::format_bytes;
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
        let appearance = section("Appearance").child(self.setting_choices(
            "Theme",
            self.settings.theme,
            [
                ("System", ThemeChoice::System),
                ("Dark", ThemeChoice::Dark),
                ("Light", ThemeChoice::Light),
            ],
            DeviceSettingsChange::SetTheme,
            cx,
        ));
        let display = section("Display")
            .child(self.setting_choices(
                "Row density",
                self.settings.row_density,
                [
                    ("Comfortable", RowDensity::Comfortable),
                    ("Compact", RowDensity::Compact),
                ],
                DeviceSettingsChange::SetRowDensity,
                cx,
            ))
            .child(self.setting_choices(
                "Text size",
                self.settings.text_size,
                [
                    ("Small", TextSize::Small),
                    ("Default", TextSize::Default),
                    ("Large", TextSize::Large),
                ],
                DeviceSettingsChange::SetTextSize,
                cx,
            ))
            .child(self.track_column_settings(cx))
            .child(self.setting_choices(
                "Player file info",
                self.settings.player_file_info,
                [("Shown", true), ("Hidden", false)],
                DeviceSettingsChange::SetPlayerFileInfo,
                cx,
            ))
            .child(self.setting_choices(
                "Scrollbar side",
                self.settings.rail_side,
                [("Left", RailSide::Left), ("Right", RailSide::Right)],
                DeviceSettingsChange::SetRailSide,
                cx,
            ))
            .child(setting_checkbox(
                "side-panel",
                "Open albums and artists in a side panel",
                self.settings.side_panel,
                Box::new(cx.listener(|this, _, _, _| {
                    let enabled = !this.settings.side_panel;
                    this.update_settings(DeviceSettingsChange::SetSidePanel(enabled));
                })),
            ));
        let body = card(520.)
            .child(dialog_header("Settings", None::<&str>, None))
            .child(
                v_flex()
                    .id("settings-sections")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .gap_3()
                    .child(appearance)
                    .child(display)
                    .child(self.download_settings(cx))
                    .child(self.notification_settings(cx)),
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

    fn setting_choices<T: Copy + PartialEq + 'static>(
        &self,
        label: &'static str,
        selected: T,
        choices: impl IntoIterator<Item = (&'static str, T)>,
        set: fn(T) -> DeviceSettingsChange,
        cx: &mut Context<Self>,
    ) -> gpui::Div {
        v_flex()
            .gap_1()
            .child(muted_text(label, label))
            .child(
                h_flex()
                    .gap_2()
                    .children(choices.into_iter().map(|(choice, value)| {
                        chip(
                            choice,
                            choice,
                            value == selected,
                            Box::new(cx.listener(move |this, _, _, _| {
                                this.update_settings(set(value));
                            })),
                        )
                    })),
            )
    }

    fn track_column_settings(&self, cx: &mut Context<Self>) -> gpui::Div {
        let columns = self.settings.columns;
        let options = [
            ("Track number", TrackColumn::Number, columns.number),
            ("Artist", TrackColumn::Artist, columns.artist),
            ("Album", TrackColumn::Album, columns.album),
            ("Year", TrackColumn::Year, columns.year),
            ("Duration", TrackColumn::Duration, columns.duration),
        ];
        v_flex().gap_1().child(field_label("Track columns")).child(
            h_flex()
                .flex_wrap()
                .gap_2()
                .children(options.map(|(label, column, visible)| {
                    setting_checkbox(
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
                })),
        )
    }

    fn auto_download_tag_settings(&self, cx: &mut Context<Self>) -> gpui::Div {
        let tags = &self.tags_view.tags;
        let chosen = self
            .settings
            .auto_download_tags
            .get(&self.library_info_view.library_id);
        v_flex()
            .gap_2()
            .child(muted_text(
                "auto-download-description",
                "Keep the tracks of these tags on this device",
            ))
            .when(tags.is_empty(), |this| {
                this.child(muted_text("auto-download-empty", "No tags yet."))
            })
            .child(
                h_flex()
                    // Its own id: a tag may be named like a column.
                    .id("auto-download-tags")
                    .flex_wrap()
                    .gap_2()
                    .children(tags.iter().map(|tag| {
                        let id = tag.id.clone();
                        let keep = chosen.is_some_and(|chosen| chosen.contains(&id));
                        setting_checkbox(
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
                    })),
            )
    }

    /// What this device keeps, and how much free space to leave.
    fn download_settings(&self, cx: &mut Context<Self>) -> gpui::Div {
        let margin = self.settings.auto_download_margin_bytes;
        let whole_library = self
            .settings
            .auto_download_libraries
            .contains(&self.library_info_view.library_id);
        section("Downloads")
            .when(self.app_mode == TapeMode::App, |this| {
                this.child(setting_checkbox(
                    "auto-download-library",
                    "Whole library",
                    whole_library,
                    Box::new(cx.listener(move |this, _, _, _| {
                        this.dispatch(AppCommand::Files(FileCommand::SetAutoDownloadLibrary {
                            keep: !whole_library,
                        }));
                    })),
                ))
                .when(!whole_library, |this| {
                    this.child(self.auto_download_tag_settings(cx))
                })
            })
            .child(self.setting_choices(
                "Stop before free space falls under",
                margin,
                [
                    ("1 GB", 1_000_000_000),
                    ("5 GB", 5_000_000_000),
                    ("10 GB", 10_000_000_000),
                    ("20 GB", 20_000_000_000),
                ],
                DeviceSettingsChange::SetAutoDownloadMargin,
                cx,
            ))
            .children(self.downloads_view.auto_download_stopped.map(|bytes| {
                warning_note(format!(
                    "Stopped: {} more would leave less than {} free.",
                    format_bytes(bytes),
                    format_bytes(margin)
                ))
            }))
    }

    fn notification_settings(&self, cx: &mut Context<Self>) -> gpui::Div {
        use NotificationPermission as Permission;
        let permission = self.status_view.notification_permission;
        let label = match permission {
            Permission::Granted | Permission::NotRequired => "Notifications allowed",
            Permission::Denied => "Notifications disabled in system settings",
            Permission::NotDetermined => "Permission needed",
            Permission::Unsupported => "Notifications unavailable",
            Permission::Unknown => "Checking notification permission…",
        };
        let preferences = self.settings.notifications;
        section("Notifications")
            .when(self.app_mode == TapeMode::App, |section| {
                section.child(
                    h_flex()
                        .flex_wrap()
                        .gap_2()
                        .child(muted_text("notification-status", label))
                        .when(permission == Permission::NotDetermined, |row| {
                            row.child(secondary_button(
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
                            ))
                        }),
                )
            })
            .child(
                h_flex()
                    .flex_wrap()
                    .gap_2()
                    .child(setting_checkbox(
                        "download-errors",
                        "Download errors",
                        preferences.download_errors,
                        Box::new(cx.listener(|this, _, _, _| {
                            this.update_settings(DeviceSettingsChange::Notifications {
                                download_errors: Some(!this.settings.notifications.download_errors),
                                now_playing: None,
                            });
                        })),
                    ))
                    .child(setting_checkbox(
                        "track-changes",
                        "Track changes while Tape is unfocused",
                        preferences.now_playing,
                        Box::new(cx.listener(|this, _, _, _| {
                            this.update_settings(DeviceSettingsChange::Notifications {
                                download_errors: None,
                                now_playing: Some(!this.settings.notifications.now_playing),
                            });
                        })),
                    )),
            )
    }
}

fn section(title: &'static str) -> gpui::Div {
    v_flex()
        .gap_2()
        .child(div().font_weight(FontWeight::SEMIBOLD).child(title))
}

fn setting_checkbox(
    id: impl Into<SharedString>,
    label: impl Into<SharedString>,
    checked: bool,
    on_click: OnClick,
) -> gpui::Stateful<gpui::Div> {
    h_flex()
        .id(ElementId::Name(id.into()))
        .p(px(4.))
        .gap_1()
        .rounded_sm()
        .cursor_pointer()
        .hover(|style| style.bg(theme().ghost_hover))
        .child(checkbox(checked))
        .child(label.into())
        .on_click(on_click)
}
