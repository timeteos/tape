use gpui::prelude::*;
use gpui::{Context, KeyDownEvent, div, px};
use tape_app::ConnectLibraryPhase;

use crate::root::{LibrarySetupModal, TapeRoot};
use crate::theme::theme;

impl TapeRoot {
    pub(crate) fn open_library_setup_modal(&mut self, modal: LibrarySetupModal) {
        self.close_search_modal();
        self.is_settings_modal_open = false;
        self.is_library_info_modal_open = false;
        if modal == LibrarySetupModal::ConnectLibrary {
            self.start_connect_library_scan();
        }
        self.library_setup_modal = Some(modal);
    }

    pub(crate) fn close_library_setup_modal(&mut self) {
        if self.library_setup_modal == Some(LibrarySetupModal::ConnectLibrary) {
            if let Err(error) = self.app_shell.stop_library_discovery() {
                self.local_error = Some(error.message);
            }
        }
        self.library_setup_modal = None;
        self.connect_library_key.clear();
    }

    pub(crate) fn start_connect_library_scan(&mut self) {
        self.connect_library_key.clear();
        if let Err(error) = self.app_shell.start_library_discovery() {
            self.local_error = Some(error.message);
        }
    }

    pub(crate) fn submit_connect_library_key(&mut self) {
        if let Err(error) = self
            .app_shell
            .submit_pairing_code(self.connect_library_key.clone())
        {
            self.local_error = Some(error.message);
        }
    }

    pub(crate) fn handle_connect_library_key_down(&mut self, event: &KeyDownEvent) -> bool {
        let key = event.keystroke.key.as_str();
        let phase = self.replication_view.connect.phase;
        match key {
            "escape" => {
                self.close_library_setup_modal();
                true
            }
            "enter" if phase == ConnectLibraryPhase::PeerFound => {
                self.submit_connect_library_key();
                true
            }
            "backspace" if phase == ConnectLibraryPhase::PeerFound => {
                self.connect_library_key.pop();
                true
            }
            _ if phase == ConnectLibraryPhase::PeerFound => {
                let modifiers = event.keystroke.modifiers;
                let allows_text = !modifiers.control
                    && !modifiers.alt
                    && !modifiers.platform
                    && !modifiers.function;

                if !allows_text {
                    return false;
                }

                let Some(text) = &event.keystroke.key_char else {
                    return false;
                };

                let mut consumed = false;
                for ch in text.chars() {
                    if self.connect_library_key.len() >= self.replication_view.connect.code_len {
                        break;
                    }

                    if ch.is_ascii_alphanumeric() {
                        self.connect_library_key.push(ch.to_ascii_uppercase());
                        consumed = true;
                    }
                }

                consumed
            }
            _ => false,
        }
    }

    pub(crate) fn render_library_setup_modal(&self, cx: &mut Context<Self>) -> gpui::AnyElement {
        let Some(modal) = self.library_setup_modal.as_ref() else {
            return div().into_any_element();
        };

        let t = theme();
        div()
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
                            .w(px(460.))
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
                            .children(match modal {
                                LibrarySetupModal::ImportMusic => {
                                    self.render_import_music_modal_body()
                                }
                                LibrarySetupModal::ConnectLibrary => {
                                    self.render_connect_library_modal_body(cx)
                                }
                            })
                            .child(div().flex().justify_between().child(Self::header_button(
                                "close-library-setup-modal",
                                "Close",
                                false,
                                cx.listener(|this, _, _, cx| {
                                    this.close_library_setup_modal();
                                    cx.notify();
                                }),
                            ))),
                    ),
            )
            .into_any_element()
    }

    fn render_import_music_modal_body(&self) -> Vec<gpui::AnyElement> {
        let t = theme();
        vec![
            div()
                .font_weight(gpui::FontWeight::SEMIBOLD)
                .child("Import music")
                .into_any_element(),
            div()
                .text_color(t.text_muted)
                .child(
                    "The import workflow will let you choose a local folder and scan it into this library.",
                )
                .into_any_element(),
        ]
    }

    fn render_connect_library_modal_body(&self, cx: &mut Context<Self>) -> Vec<gpui::AnyElement> {
        let t = theme();
        let mut children = vec![
            div()
                .font_weight(gpui::FontWeight::SEMIBOLD)
                .child("Connect to an existing library")
                .into_any_element(),
            div()
                .text_color(t.text_muted)
                .child(match self.replication_view.connect.phase {
                    ConnectLibraryPhase::Idle => {
                        "Connection is idle. Start scanning to find a running Tape app."
                    }
                    ConnectLibraryPhase::Scanning => {
                        "Looking for a running Tape app on the local network."
                    }
                    ConnectLibraryPhase::PeerFound => {
                        "A Tape app was found. Type the 6-character pairing key shown on that device."
                    }
                    ConnectLibraryPhase::Pairing => "Sending the pairing key to the discovered app.",
                    ConnectLibraryPhase::Syncing => {
                        "Pairing key accepted locally. Synchronization is starting."
                    }
                    ConnectLibraryPhase::Connected => "This device is connected to the library.",
                    ConnectLibraryPhase::Failed => {
                        "The pairing key was rejected or the peer became unavailable."
                    }
                })
                .into_any_element(),
        ];

        match self.replication_view.connect.phase {
            ConnectLibraryPhase::Idle => {
                children.push(Self::header_button(
                    "start-connect-library-scan",
                    "Scan local network",
                    false,
                    cx.listener(|this, _, _, cx| {
                        this.start_connect_library_scan();
                        cx.notify();
                    }),
                ));
            }
            ConnectLibraryPhase::Scanning => {
                children.push(
                    div()
                        .w_full()
                        .min_h(px(40.))
                        .px_3()
                        .py_2()
                        .bg(t.bg_input)
                        .border_1()
                        .border_color(t.border_input)
                        .rounded_md()
                        .text_color(t.text_muted)
                        .child("Scanning local network...")
                        .into_any_element(),
                );
            }
            ConnectLibraryPhase::PeerFound => {
                children.push(
                    div()
                        .w_full()
                        .min_h(px(40.))
                        .px_3()
                        .py_2()
                        .bg(t.bg_input)
                        .border_1()
                        .border_color(t.border_input)
                        .rounded_md()
                        .child(if self.connect_library_key.is_empty() {
                            "PAIRING KEY".to_owned()
                        } else {
                            format!("{}|", self.connect_library_key)
                        })
                        .into_any_element(),
                );
                children.push(
                    div()
                        .text_sm()
                        .text_color(t.text_muted)
                        .child(format!(
                            "Uppercase alphanumeric, {} characters. Enter submits.",
                            self.replication_view.connect.code_len
                        ))
                        .into_any_element(),
                );
            }
            ConnectLibraryPhase::Pairing => {
                children.push(
                    div()
                        .w_full()
                        .min_h(px(40.))
                        .px_3()
                        .py_2()
                        .bg(t.bg_input)
                        .border_1()
                        .border_color(t.border_input)
                        .rounded_md()
                        .text_color(t.text_muted)
                        .child("Sending pairing key...")
                        .into_any_element(),
                );
            }
            ConnectLibraryPhase::Syncing => {
                children.push(
                    div()
                        .w_full()
                        .min_h(px(40.))
                        .px_3()
                        .py_2()
                        .bg(t.bg_input)
                        .border_1()
                        .border_color(t.border_input)
                        .rounded_md()
                        .text_color(t.text_muted)
                        .child("Starting synchronization...")
                        .into_any_element(),
                );
            }
            ConnectLibraryPhase::Connected => {
                children.push(
                    div()
                        .w_full()
                        .min_h(px(40.))
                        .px_3()
                        .py_2()
                        .bg(t.bg_input)
                        .border_1()
                        .border_color(t.border_input)
                        .rounded_md()
                        .text_color(t.text_muted)
                        .child("Connected.")
                        .into_any_element(),
                );
            }
            ConnectLibraryPhase::Failed => {
                children.push(Self::header_button(
                    "retry-connect-library",
                    "Scan again",
                    false,
                    cx.listener(|this, _, _, cx| {
                        this.start_connect_library_scan();
                        cx.notify();
                    }),
                ));
            }
        }

        if let Some(feedback) = self.replication_view.connect.message.as_ref() {
            children.push(
                div()
                    .text_sm()
                    .text_color(t.text_muted)
                    .child(feedback.clone())
                    .into_any_element(),
            );
        }

        children
    }
}
