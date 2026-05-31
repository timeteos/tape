use gpui::prelude::*;
use gpui::{Context, KeyDownEvent, PathPromptOptions, div, px, svg};

use tape_app::{AppCommand, SetupCommand};

use crate::icons::Icon;
use crate::root::{ImportState, LibrarySetupModal, TapeRoot};
use crate::theme::theme;

impl TapeRoot {
    pub(crate) fn open_library_setup_modal(&mut self, modal: LibrarySetupModal) {
        self.close_search_modal();
        self.is_settings_modal_open = false;
        self.close_library_info_modal();
        match modal {
            LibrarySetupModal::ConnectLibrary => self.start_connect_library_scan(),
            LibrarySetupModal::CreateLibrary => {
                self.create_library_name = self.app_shell.config().library_name.clone();
            }
            LibrarySetupModal::ImportMusic => {}
        }
        self.library_setup_modal = Some(modal);
    }

    pub(crate) fn close_library_setup_modal(&mut self) {
        if self.library_setup_modal == Some(LibrarySetupModal::ConnectLibrary) {
            self.dispatch_setup(SetupCommand::StopLibraryDiscovery);
        }
        self.library_setup_modal = None;
        self.connect_library_peer_id = None;
        self.connect_library_key.clear();
        self.create_library_name.clear();
        self.import_state = ImportState::Idle;
    }

    pub(crate) fn submit_create_library(&mut self) {
        let name = self.create_library_name.trim().to_owned();
        if name.is_empty() {
            self.local_error = Some("Library name cannot be empty.".to_owned());
            return;
        }
        self.dispatch_setup(SetupCommand::CreateLibrary { name });
    }

    pub(crate) fn start_connect_library_scan(&mut self) {
        self.connect_library_peer_id = None;
        self.connect_library_key.clear();
        self.dispatch_setup(SetupCommand::StartLibraryDiscovery);
    }

    pub(crate) fn submit_connect_library_key(&mut self) {
        let Some(peer_id) = self.connect_library_peer_id.clone() else {
            self.local_error = Some("Select a library before entering the pairing key.".to_owned());
            return;
        };
        if self.connect_library_key.len() != 6 {
            self.local_error =
                Some("Pairing key must be 6 uppercase alphanumeric characters.".to_owned());
            return;
        }
        self.dispatch_setup(SetupCommand::SubmitPairingCode {
            peer_id,
            code: self.connect_library_key.clone(),
        });
        if self.local_error.is_none() {
            self.library_setup_modal = None;
            self.connect_library_peer_id = None;
            self.connect_library_key.clear();
        }
    }

    pub(crate) fn handle_connect_library_key_down(&mut self, event: &KeyDownEvent) -> bool {
        let key = event.keystroke.key.as_str();
        match key {
            "escape" => {
                self.close_library_setup_modal();
                true
            }
            "enter"
                if self.connect_library_peer_id.is_some()
                    && !self.connect_library_key.is_empty() =>
            {
                self.submit_connect_library_key();
                true
            }
            "backspace" if self.connect_library_peer_id.is_some() => {
                self.connect_library_key.pop();
                true
            }
            _ => {
                let modifiers = event.keystroke.modifiers;
                let allows_text = !modifiers.control
                    && !modifiers.alt
                    && !modifiers.platform
                    && !modifiers.function;

                if !allows_text || self.connect_library_peer_id.is_none() {
                    return false;
                }

                let Some(text) = &event.keystroke.key_char else {
                    return false;
                };

                let mut consumed = false;
                for ch in text.chars() {
                    if ch.is_ascii_alphanumeric() {
                        if self.connect_library_key.len() < 6 {
                            self.connect_library_key.push(ch.to_ascii_uppercase());
                        }
                        consumed = true;
                    }
                }

                consumed
            }
        }
    }

    pub(crate) fn handle_create_library_key_down(&mut self, event: &KeyDownEvent) -> bool {
        match event.keystroke.key.as_str() {
            "escape" => {
                self.close_library_setup_modal();
                true
            }
            "enter" => {
                self.submit_create_library();
                true
            }
            "backspace" => {
                self.create_library_name.pop();
                true
            }
            _ => {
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

                if text.chars().any(char::is_control) {
                    return false;
                }

                self.create_library_name.push_str(text);
                true
            }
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
                                LibrarySetupModal::CreateLibrary => {
                                    self.render_create_library_modal_body(cx)
                                }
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

    fn render_create_library_modal_body(&self, cx: &mut Context<Self>) -> Vec<gpui::AnyElement> {
        let t = theme();
        vec![
            div()
                .font_weight(gpui::FontWeight::SEMIBOLD)
                .child("Create library")
                .into_any_element(),
            div()
                .text_color(t.text_muted)
                .child("Choose the name shown for this library on your devices.")
                .into_any_element(),
            div()
                .w_full()
                .min_h(px(40.))
                .px_3()
                .py_2()
                .bg(t.bg_input)
                .border_1()
                .border_color(t.border_input)
                .rounded_md()
                .child(if self.create_library_name.is_empty() {
                    "Library name".to_owned()
                } else {
                    format!("{}|", self.create_library_name)
                })
                .into_any_element(),
            div()
                .flex()
                .justify_end()
                .gap_2()
                .child(Self::header_button(
                    "cancel-create-library",
                    "Cancel",
                    false,
                    cx.listener(|this, _, _, cx| {
                        this.close_library_setup_modal();
                        cx.notify();
                    }),
                ))
                .child(Self::header_button(
                    "confirm-create-library",
                    "Create",
                    false,
                    cx.listener(|this, _, _, cx| {
                        this.submit_create_library();
                        cx.notify();
                    }),
                ))
                .into_any_element(),
        ]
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
                                    this.dispatch(AppCommand::ImportPath(path));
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
                let progress = self.status_view.import.as_ref();
                let progress_label = progress
                    .map(|progress| match progress.phase {
                        tape_app::ImportProgressPhase::Scanning => match progress.total {
                            Some(total) => {
                                format!("Scanning {} of {} files", progress.completed, total)
                            }
                            None => "Scanning files".to_owned(),
                        },
                        tape_app::ImportProgressPhase::Committing => {
                            format!("Writing {} tracks", progress.completed)
                        }
                        tape_app::ImportProgressPhase::Finished => {
                            format!("Imported {} tracks", progress.imported_tracks)
                        }
                    })
                    .unwrap_or_else(|| "Preparing import".to_owned());
                let progress_ratio = progress
                    .and_then(|progress| {
                        progress
                            .total
                            .filter(|total| *total > 0)
                            .map(|total| progress.completed as f32 / total as f32)
                    })
                    .unwrap_or(0.0)
                    .clamp(0.0, 1.0);
                let progress_width = gpui::relative(progress_ratio);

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
                                .child(
                                    div()
                                        .h_full()
                                        .w(progress_width)
                                        .rounded(px(2.))
                                        .bg(t.accent),
                                ),
                        )
                        .child(
                            div()
                                .text_sm()
                                .text_color(t.text_muted)
                                .child(progress_label),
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
                .child(if self.replication_view.is_discovering {
                    "Looking for running Tape libraries on the local network."
                } else {
                    "Discovery is stopped."
                })
                .into_any_element(),
        ];

        if !self.replication_view.is_discovering {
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

        if self.replication_view.peers.is_empty() {
            children.push(
                div()
                    .w_full()
                    .min_h(px(52.))
                    .px_3()
                    .py_3()
                    .bg(t.bg_input)
                    .border_1()
                    .border_color(t.border)
                    .rounded_md()
                    .text_color(t.text_muted)
                    .child(if self.replication_view.is_discovering {
                        "No libraries found yet."
                    } else {
                        "Start discovery to see available libraries."
                    })
                    .into_any_element(),
            );
        } else {
            children.push(
                div()
                    .w_full()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .children(
                        self.replication_view
                            .peers
                            .iter()
                            .enumerate()
                            .map(|(index, peer)| self.render_connect_library_peer(index, peer, cx)),
                    )
                    .into_any_element(),
            );
        }

        children.extend(self.render_setup_replication_tasks());

        if let Some(error) = self.local_error.as_ref() {
            children.push(
                div()
                    .text_sm()
                    .text_color(t.text_error)
                    .child(error.clone())
                    .into_any_element(),
            );
        }

        if let Some(error) = self.replication_view.last_error.as_ref() {
            children.push(
                div()
                    .text_sm()
                    .text_color(t.text_error)
                    .child(error.clone())
                    .into_any_element(),
            );
        }

        children
    }

    fn render_connect_library_peer(
        &self,
        index: usize,
        peer: &tape_app::PeerViewModel,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        let t = theme();
        let selected = self
            .connect_library_peer_id
            .as_ref()
            .is_some_and(|peer_id| peer_id == &peer.id);
        let peer_id = peer.id.clone();

        let mut card = div()
            .id(("connect-library-peer", index))
            .w_full()
            .flex()
            .flex_col()
            .gap_2()
            .px_3()
            .py_3()
            .bg(if selected { t.bg_active } else { t.bg_input })
            .border_1()
            .border_color(if selected { t.border_input } else { t.border })
            .rounded_md()
            .cursor_pointer()
            .hover(|style| style.bg(theme().bg_muted))
            .on_click(cx.listener(move |this, _, _, cx| {
                this.connect_library_peer_id = Some(peer_id.clone());
                this.connect_library_key.clear();
                this.local_error = None;
                cx.notify();
            }))
            .child(
                div()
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
                            .text_color(if selected {
                                t.text_primary
                            } else {
                                t.text_muted
                            })
                            .child(if selected { "Selected" } else { "Choose" }),
                    ),
            );

        if selected {
            let can_submit = self.connect_library_key.len() == 6;
            card = card
                .child(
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
                        }),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap_2()
                        .child(
                            div()
                                .text_sm()
                                .text_color(t.text_muted)
                                .child("6 uppercase alphanumeric characters."),
                        )
                        .child(
                            div()
                                .id("submit-connect-library-key")
                                .px_3()
                                .py_2()
                                .bg(if can_submit { t.bg_base } else { t.bg_muted })
                                .hover(|style| style.bg(theme().bg_muted))
                                .rounded_md()
                                .cursor_pointer()
                                .text_color(if can_submit {
                                    t.text_primary
                                } else {
                                    t.text_muted
                                })
                                .child("Connect")
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.submit_connect_library_key();
                                    cx.notify();
                                })),
                        ),
                );
        }

        card.into_any_element()
    }

    pub(crate) fn render_setup_replication_tasks(&self) -> Vec<gpui::AnyElement> {
        let t = theme();
        let mut children = Vec::new();

        for task in &self.replication_view.tasks {
            let mut row = div()
                .w_full()
                .flex()
                .flex_col()
                .gap_2()
                .text_color(t.text_muted)
                .child(task.label.clone());

            if let Some(progress) = task.progress {
                let ratio = if progress.total > 0 {
                    progress.completed as f32 / progress.total as f32
                } else {
                    0.0
                }
                .clamp(0.0, 1.0);

                row = row
                    .child(
                        div()
                            .w_full()
                            .h(px(4.))
                            .rounded(px(2.))
                            .bg(t.bg_muted)
                            .overflow_hidden()
                            .child(
                                div()
                                    .h_full()
                                    .w(gpui::relative(ratio))
                                    .rounded(px(2.))
                                    .bg(t.accent),
                            ),
                    )
                    .child(
                        div()
                            .text_sm()
                            .text_color(t.text_muted)
                            .child(format!("{} / {}", progress.completed, progress.total)),
                    );
            }

            children.push(row.into_any_element());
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
