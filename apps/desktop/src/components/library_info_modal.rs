use gpui::prelude::*;
use gpui::{Context, div, px};
use tape_app::{AppCommand, PeerStatus};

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
        if self.is_library_info_modal_open {
            self.dispatch(AppCommand::CancelPairingServer);
        }
        self.is_library_info_modal_open = false;
    }

    pub(crate) fn start_add_device_pairing(&mut self) {
        self.dispatch(AppCommand::StartPairingServer);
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

        let t = theme();
        let info = &self.library_info_view;
        let connected_peers = self
            .replication_view
            .peers
            .iter()
            .filter(|peer| peer.status == PeerStatus::Available)
            .collect::<Vec<_>>();
        let mut rows = vec![
            self.render_library_info_row("Device name", info.device_name.clone()),
            self.render_library_info_row("Device ID", info.device_id.clone()),
            self.render_library_info_row("Database path", info.database_path.display().to_string()),
            self.render_library_info_row("Files path", info.files_path.display().to_string()),
        ];

        rows.push(
            div()
                .mt_2()
                .border_t_1()
                .border_color(t.border)
                .pt_3()
                .flex()
                .flex_col()
                .gap_2()
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .child(
                            div()
                                .font_weight(gpui::FontWeight::SEMIBOLD)
                                .child("Connected devices"),
                        )
                        .child(
                            div()
                                .text_sm()
                                .text_color(t.text_muted)
                                .child(connected_peers.len().to_string()),
                        ),
                )
                .child(if connected_peers.is_empty() {
                    div()
                        .text_sm()
                        .text_color(t.text_muted)
                        .child("No devices are currently connected.")
                } else {
                    div()
                        .flex()
                        .flex_col()
                        .gap_2()
                        .children(connected_peers.into_iter().map(|peer| {
                            div()
                                .px_3()
                                .py_2()
                                .rounded_md()
                                .bg(t.bg_input)
                                .border_1()
                                .border_color(t.border)
                                .flex()
                                .items_center()
                                .justify_between()
                                .gap_3()
                                .child(
                                    div()
                                        .flex()
                                        .flex_col()
                                        .gap_1()
                                        .child(
                                            div()
                                                .font_weight(gpui::FontWeight::SEMIBOLD)
                                                .child(peer.name.clone()),
                                        )
                                        .child(
                                            div()
                                                .text_sm()
                                                .text_color(t.text_muted)
                                                .child(peer.id.clone()),
                                        ),
                                )
                                .child(
                                    div()
                                        .text_sm()
                                        .text_color(t.text_secondary)
                                        .child("Connected"),
                                )
                        }))
                })
                .into_any_element(),
        );

        rows.push(
            div()
                .border_t_1()
                .border_color(t.border)
                .pt_3()
                .flex()
                .flex_col()
                .gap_2()
                .child(Self::header_button(
                    "add-new-device",
                    "Add new device",
                    false,
                    cx.listener(|this, _, _, cx| {
                        this.start_add_device_pairing();
                        cx.notify();
                    }),
                ))
                .child(self.render_pairing_code_state())
                .into_any_element(),
        );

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

    fn render_pairing_code_state(&self) -> gpui::AnyElement {
        let t = theme();
        match self.replication_view.pairing_code.as_ref() {
            None => div()
                .text_sm()
                .text_color(t.text_muted)
                .child("Generate a fresh code when the other device is ready.")
                .into_any_element(),
            Some(code) => div()
                .px_3()
                .py_2()
                .rounded_md()
                .bg(t.bg_input)
                .border_1()
                .border_color(t.border_input)
                .font_weight(gpui::FontWeight::SEMIBOLD)
                .child(code.clone())
                .into_any_element(),
        }
    }
}
