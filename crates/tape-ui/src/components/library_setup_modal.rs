use gpui::prelude::*;
use gpui::{Context, KeyDownEvent, PathPromptOptions, div, px, svg};

use tape_app::ConnectLibraryPhase;

use crate::icons::Icon;
use crate::root::{ImportState, LibrarySetupModal, TapeRoot};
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
        self.import_state = ImportState::Idle;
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
                                    self.render_import_music_modal_body(cx)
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

    fn render_import_music_modal_body(&self, cx: &mut Context<Self>) -> Vec<gpui::AnyElement> {
        let t = theme();
        let mut children = vec![
            div()
                .font_weight(gpui::FontWeight::SEMIBOLD)
                .child("Import music")
                .into_any_element(),
        ];

        match &self.import_state {
            ImportState::Idle => {
                children.push(
                    div()
                        .id("browse-filesystem")
                        .flex()
                        .items_center()
                        .gap_2()
                        .py_2()
                        .px_2()
                        .cursor_pointer()
                        .rounded_md()
                        .hover(|style| style.bg(theme().bg_muted))
                        .text_color(t.text_muted)
                        .child(
                            svg()
                                .path(Icon::FolderOpen.asset_path())
                                .w(px(20.))
                                .h(px(20.))
                                .text_color(t.text_muted),
                        )
                        .child("Browse filesystem for music..")
                        .on_click(cx.listener(|this, _, _window, cx| {
                            this.import_state = ImportState::PickingPath;
                            cx.notify();

                            let receiver = cx.prompt_for_paths(PathPromptOptions {
                                files: false,
                                directories: true,
                                multiple: false,
                                prompt: None,
                            });

                            cx.spawn(async move |this, cx| {
                                let result = receiver.await;
                                let paths = match result {
                                    Ok(Ok(Some(paths))) => paths,
                                    _ => {
                                        let _ = this.update(cx, |this, cx| {
                                            this.import_state = ImportState::Idle;
                                            cx.notify();
                                        });
                                        return;
                                    }
                                };

                                let Some(path) = paths.into_iter().next() else {
                                    let _ = this.update(cx, |this, cx| {
                                        this.import_state = ImportState::Idle;
                                        cx.notify();
                                    });
                                    return;
                                };

                                let _ = this.update(cx, |this, cx| {
                                    this.import_state =
                                        ImportState::Scanning { path: path.clone() };
                                    cx.notify();

                                    let scan_path = path.clone();
                                    let scan_task = cx.background_spawn(async move {
                                        scan_directory_preview(&scan_path)
                                    });

                                    cx.spawn(async move |this, cx| {
                                        let (audio_files, ignored_files) = scan_task.await;
                                        let _ = this.update(cx, |this, cx| {
                                            this.import_state = ImportState::Preview {
                                                path,
                                                audio_files,
                                                ignored_files,
                                            };
                                            cx.notify();
                                        });
                                    })
                                    .detach();
                                });
                            })
                            .detach();
                        }))
                        .into_any_element(),
                );
            }
            ImportState::PickingPath => {
                children.push(
                    div()
                        .text_color(t.text_muted)
                        .child("Waiting for file selection...")
                        .into_any_element(),
                );
            }
            ImportState::Scanning { path } => {
                children.push(
                    div()
                        .text_color(t.text_muted)
                        .child(format!("Scanning {}...", path.display()))
                        .into_any_element(),
                );
            }
            ImportState::Preview {
                path,
                audio_files,
                ignored_files,
            } => {
                let audio_files = *audio_files;
                let ignored_files = *ignored_files;
                let path_display = path.display().to_string();
                let import_path = path.clone();

                children.push(
                    div()
                        .flex()
                        .flex_col()
                        .gap_2()
                        .child(
                            div()
                                .text_sm()
                                .text_color(t.text_secondary)
                                .child(path_display),
                        )
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .gap_1()
                                .child(div().text_sm().child(format!(
                                    "{} audio file{} found",
                                    audio_files,
                                    if audio_files == 1 { "" } else { "s" }
                                )))
                                .child(div().text_sm().text_color(t.text_muted).child(format!(
                                    "{} non-audio file{} will be ignored",
                                    ignored_files,
                                    if ignored_files == 1 { "" } else { "s" }
                                ))),
                        )
                        .into_any_element(),
                );

                if audio_files > 0 {
                    children.push(
                        div()
                            .flex()
                            .gap_2()
                            .child(Self::header_button(
                                "confirm-import",
                                format!(
                                    "Import {} track{}",
                                    audio_files,
                                    if audio_files == 1 { "" } else { "s" }
                                ),
                                false,
                                cx.listener(move |this, _, _, cx| {
                                    this.import_state = ImportState::Importing {
                                        path: import_path.clone(),
                                    };
                                    cx.notify();
                                    let path = import_path.clone();
                                    if let Err(error) = this.app_shell.import_path(path) {
                                        this.local_error = Some(error.message);
                                        this.import_state = ImportState::Idle;
                                        cx.notify();
                                        return;
                                    }
                                    // The import runs asynchronously on the app controller.
                                    // The library subscription handler in root.rs will
                                    // detect the Importing state and auto-close the modal
                                    // once the library refreshes.
                                }),
                            ))
                            .child(Self::header_button(
                                "cancel-import-preview",
                                "Pick another folder",
                                false,
                                cx.listener(|this, _, _, cx| {
                                    this.import_state = ImportState::Idle;
                                    cx.notify();
                                }),
                            ))
                            .into_any_element(),
                    );
                } else {
                    children.push(
                        div()
                            .text_color(t.text_muted)
                            .child("No audio files found in this folder.")
                            .into_any_element(),
                    );
                    children.push(Self::header_button(
                        "pick-another-folder",
                        "Pick another folder",
                        false,
                        cx.listener(|this, _, _, cx| {
                            this.import_state = ImportState::Idle;
                            cx.notify();
                        }),
                    ));
                }
            }
            ImportState::Importing { path } => {
                children.push(
                    div()
                        .flex()
                        .flex_col()
                        .gap_2()
                        .child(
                            div()
                                .text_color(t.text_muted)
                                .child(format!("Importing from {}...", path.display())),
                        )
                        .child(
                            div()
                                .w_full()
                                .h(px(4.))
                                .rounded(px(2.))
                                .bg(t.bg_muted)
                                .overflow_hidden()
                                .child(div().h_full().w_1_3().rounded(px(2.)).bg(t.accent)),
                        )
                        .child(
                            div()
                                .text_sm()
                                .text_color(t.text_muted)
                                .child("This may take a moment..."),
                        )
                        .into_any_element(),
                );
            }
        }

        children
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

/// Scans a directory recursively and counts audio vs non-audio files for
/// preview purposes. Returns `(audio_files, ignored_files)`.
fn scan_directory_preview(root: &std::path::Path) -> (usize, usize) {
    let audio_extensions: &[&str] = &[
        "aac", "aiff", "flac", "m4a", "mp3", "mp4", "ogg", "opus", "wav", "wma",
    ];

    fn is_audio_file(path: &std::path::Path, extensions: &[&str]) -> bool {
        path.extension()
            .and_then(|ext| ext.to_str())
            .map(|ext| extensions.contains(&ext.to_ascii_lowercase().as_str()))
            .unwrap_or(false)
    }

    if root.is_file() {
        return if is_audio_file(root, audio_extensions) {
            (1, 0)
        } else {
            (0, 1)
        };
    }

    let mut audio = 0usize;
    let mut ignored = 0usize;
    let mut dirs = vec![root.to_path_buf()];

    while let Some(dir) = dirs.pop() {
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let Ok(ft) = entry.file_type() else { continue };
            if ft.is_dir() {
                dirs.push(entry.path());
            } else if ft.is_file() {
                if is_audio_file(&entry.path(), audio_extensions) {
                    audio += 1;
                } else {
                    ignored += 1;
                }
            }
        }
    }

    (audio, ignored)
}
