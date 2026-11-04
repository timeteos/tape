use gpui::prelude::*;
use gpui::{Context, KeyDownEvent, PathPromptOptions, div, px, svg};

use tape_app::{AppCommand, ImportProgressPhase, SetupCommand};

use crate::icons::Icon;
use crate::root::{ImportState, LibrarySetupModal, TapeRoot};
use crate::theme::theme;

impl TapeRoot {
    pub(crate) fn open_library_setup_modal(&mut self, modal: LibrarySetupModal) {
        self.close_search_modal();
        self.is_settings_modal_open = false;
        self.close_library_info_modal();
        match modal {
            LibrarySetupModal::CreateLibrary => {
                self.create_library_name = self.app_shell.config().library_name.clone();
            }
            LibrarySetupModal::JoinLibrary => self.join_code.clear(),
            LibrarySetupModal::ImportMusic => {}
        }
        self.library_setup_modal = Some(modal);
    }

    pub(crate) fn close_library_setup_modal(&mut self) {
        self.library_setup_modal = None;
        self.create_library_name.clear();
        self.join_code.clear();
        self.import_state = ImportState::Idle;
    }

    pub(crate) fn submit_join_library(&mut self) {
        let code = self.join_code.trim().to_owned();
        if code.is_empty() {
            self.local_error = Some("Type the code shown on the other device.".to_owned());
            return;
        }
        self.dispatch_setup(SetupCommand::JoinLibrary { code });
    }

    pub(crate) fn handle_join_library_key_down(&mut self, event: &KeyDownEvent) -> bool {
        match event.keystroke.key.as_str() {
            "escape" => {
                self.close_library_setup_modal();
                true
            }
            "enter" => {
                self.submit_join_library();
                true
            }
            "backspace" => {
                self.join_code.pop();
                true
            }
            _ => {
                let modifiers = event.keystroke.modifiers;
                if modifiers.control || modifiers.alt || modifiers.platform || modifiers.function {
                    return false;
                }
                let Some(text) = &event.keystroke.key_char else {
                    return false;
                };
                if !text.chars().all(|c| c.is_ascii_alphanumeric() || c == '-') {
                    return false;
                }
                if self.join_code.len() < 16 {
                    self.join_code.push_str(&text.to_ascii_uppercase());
                }
                true
            }
        }
    }

    pub(crate) fn submit_create_library(&mut self) {
        let name = self.create_library_name.trim().to_owned();
        if name.is_empty() {
            self.local_error = Some("Library name cannot be empty.".to_owned());
            return;
        }
        self.dispatch_setup(SetupCommand::CreateLibrary { name });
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
                                LibrarySetupModal::JoinLibrary => {
                                    self.render_join_library_modal_body(cx)
                                }
                                LibrarySetupModal::ImportMusic => {
                                    self.render_import_music_modal_body(cx)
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

    fn render_join_library_modal_body(&self, cx: &mut Context<Self>) -> Vec<gpui::AnyElement> {
        let t = theme();
        vec![
            div()
                .font_weight(gpui::FontWeight::SEMIBOLD)
                .child("Join a library")
                .into_any_element(),
            div()
                .text_color(t.text_muted)
                .child(
                    "On a device that has the library, open the library info and choose \
                     \"Add a device\", then type the code it shows. Both devices must be on \
                     the same network.",
                )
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
                .text_xl()
                .child(if self.join_code.is_empty() {
                    "XXXX-XXXX".to_owned()
                } else {
                    format!("{}|", self.join_code)
                })
                .into_any_element(),
            div()
                .flex()
                .justify_end()
                .gap_2()
                .child(Self::header_button(
                    "cancel-join-library",
                    "Cancel",
                    false,
                    cx.listener(|this, _, _, cx| {
                        this.close_library_setup_modal();
                        cx.notify();
                    }),
                ))
                .child(Self::header_button(
                    "confirm-join-library",
                    "Join",
                    false,
                    cx.listener(|this, _, _, cx| {
                        this.submit_join_library();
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
                                    // The same listing as the import's.
                                    let scan_task = cx.background_spawn(async move {
                                        tape_import::list(&scan_path)
                                            .map_or(0, |sources| sources.len())
                                    });

                                    cx.spawn(async move |this, cx| {
                                        let audio_files = scan_task.await;
                                        let _ = this.update(cx, |this, cx| {
                                            this.import_state =
                                                ImportState::Preview { path, audio_files };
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
            ImportState::Preview { path, audio_files } => {
                let audio_files = *audio_files;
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
                        .child(div().text_sm().child(format!(
                            "{} audio file{} found",
                            audio_files,
                            if audio_files == 1 { "" } else { "s" }
                        )))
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
                                    // The import runs in the background; the
                                    // modal follows it until it is closed.
                                    this.dispatch(AppCommand::ImportPath(path));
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
                    .map(|progress| {
                        let plural = |count: usize| if count == 1 { "" } else { "s" };
                        let mut label = match progress.phase {
                            ImportProgressPhase::Listing => "Looking for files".to_owned(),
                            ImportProgressPhase::Importing => format!(
                                "{} of {} files",
                                progress.done,
                                progress.total.unwrap_or(0)
                            ),
                            ImportProgressPhase::Finished => "Done".to_owned(),
                            ImportProgressPhase::Cancelled => "Stopped".to_owned(),
                        };
                        label.push_str(&format!(
                            ": {} track{} imported",
                            progress.imported,
                            plural(progress.imported)
                        ));
                        if progress.already_there > 0 {
                            label.push_str(&format!(
                                ", {} already in the library",
                                progress.already_there
                            ));
                        }
                        if progress.unsupported > 0 {
                            label.push_str(&format!(", {} not supported", progress.unsupported));
                        }
                        if progress.failed > 0 {
                            label.push_str(&format!(", {} failed", progress.failed));
                        }
                        label
                    })
                    .unwrap_or_else(|| "Preparing import".to_owned());
                let running = progress.is_none_or(|progress| {
                    matches!(
                        progress.phase,
                        ImportProgressPhase::Listing | ImportProgressPhase::Importing
                    )
                });
                let problems: Vec<String> = progress
                    .map(|progress| {
                        progress
                            .problems
                            .iter()
                            .map(|(path, reason)| {
                                let name = path
                                    .file_name()
                                    .map(|name| name.to_string_lossy().into_owned())
                                    .unwrap_or_default();
                                format!("{name}: {reason}")
                            })
                            .collect()
                    })
                    .unwrap_or_default();
                let progress_ratio = progress
                    .and_then(|progress| {
                        progress
                            .total
                            .filter(|total| *total > 0)
                            .map(|total| progress.done as f32 / total as f32)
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
                if !problems.is_empty() {
                    children.push(
                        div()
                            .id("import-problems")
                            .flex()
                            .flex_col()
                            .gap_1()
                            .max_h(px(160.))
                            .overflow_y_scroll()
                            .text_xs()
                            .text_color(t.text_muted)
                            .children(problems.into_iter().map(|problem| div().child(problem)))
                            .into_any_element(),
                    );
                }
                children.push(if running {
                    Self::header_button(
                        "cancel-import",
                        "Stop importing",
                        false,
                        cx.listener(|this, _, _, cx| {
                            this.dispatch(AppCommand::CancelImports);
                            cx.notify();
                        }),
                    )
                } else {
                    Self::header_button(
                        "close-import",
                        "Close",
                        false,
                        cx.listener(|this, _, _, cx| {
                            this.close_library_setup_modal();
                            cx.notify();
                        }),
                    )
                });
            }
        }

        children
    }
}
