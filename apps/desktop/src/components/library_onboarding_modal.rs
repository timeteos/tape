use gpui::prelude::*;
use gpui::{Context, Entity, PathPromptOptions, Window, div, px};

use tape_app::{
    AppCommand, ImportCommand, ImportProgressPhase, JoiningViewModel, OnboardingCommand,
};

use crate::components::text_input::{Edited, TextInput};
use crate::components::ui::{h_flex, header_button, icon, modal_card, modal_layer, v_flex};
use crate::icons::Icon;
use crate::root::overlays::{LibraryOnboarding, Overlay};
use crate::root::{ImportState, LibraryOnboardingModal, TapeRoot};
use crate::theme::theme;

/// The longest pairing code.
const JOIN_CODE_LIMIT: usize = 16;

impl TapeRoot {
    pub(crate) fn open_library_onboarding_modal(
        &mut self,
        modal: LibraryOnboardingModal,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let onboarding = match modal {
            LibraryOnboardingModal::CreateLibrary => {
                let name = self.app_shell.config().library_name.clone();
                LibraryOnboarding::Create(cx.new(|cx| TextInput::new(name, cx)))
            }
            LibraryOnboardingModal::JoinLibrary => {
                let input = cx.new(|cx| {
                    let mut input = TextInput::new("", cx);
                    input.set_placeholder("XXXX-XXXX-XXXX");
                    input
                });
                // A code is upper case letters, digits and dashes.
                let subscription =
                    cx.subscribe(&input, |_, input: Entity<TextInput>, _: &Edited, cx| {
                        let text = input.read(cx).text();
                        let code: String = text
                            .chars()
                            .filter(|c| c.is_ascii_alphanumeric() || *c == '-')
                            .take(JOIN_CODE_LIMIT)
                            .map(|c| c.to_ascii_uppercase())
                            .collect();
                        if code != text {
                            input.update(cx, |input, cx| input.set_text(code, cx));
                        }
                    });
                LibraryOnboarding::Join {
                    input,
                    _subscription: subscription,
                }
            }
            LibraryOnboardingModal::ImportMusic => LibraryOnboarding::Import,
        };
        self.open_overlay(Overlay::LibraryOnboarding(onboarding), window, cx);
    }

    pub(crate) fn submit_join_library(&mut self, code: &str) {
        if self.joining != JoiningViewModel::Idle {
            return;
        }
        let code = code.trim().to_owned();
        if code.is_empty() {
            self.local_error = Some("Type the code shown on the other device.".to_owned());
            return;
        }
        self.dispatch_onboarding(OnboardingCommand::JoinLibrary { code });
    }

    pub(crate) fn submit_create_library(&mut self, name: &str) {
        let name = name.trim().to_owned();
        if name.is_empty() {
            self.local_error = Some("Library name cannot be empty.".to_owned());
            return;
        }
        self.dispatch_onboarding(OnboardingCommand::CreateLibrary { name });
    }

    pub(crate) fn render_library_onboarding_modal(
        &self,
        onboarding: &LibraryOnboarding,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        let card = modal_card(460.)
            .px(px(16.))
            .py(px(16.))
            .gap_3()
            .children(match onboarding {
                LibraryOnboarding::Create(input) => {
                    self.render_create_library_modal_body(input.clone(), cx)
                }
                LibraryOnboarding::Join { input, .. } => {
                    self.render_join_library_modal_body(input.clone(), cx)
                }
                LibraryOnboarding::Import => self.render_import_music_modal_body(cx),
            })
            .child(div().flex().justify_between().child(header_button(
                "close-library-onboarding-modal",
                "Close",
                false,
                cx.listener(|this, _, window, cx| this.close_overlay(window, cx)),
            )));
        modal_layer("library-onboarding-modal-backdrop", card, None)
    }

    fn render_create_library_modal_body(
        &self,
        input: Entity<TextInput>,
        cx: &mut Context<Self>,
    ) -> Vec<gpui::AnyElement> {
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
            input.clone().into_any_element(),
            div()
                .flex()
                .justify_end()
                .gap_2()
                .child(header_button(
                    "cancel-create-library",
                    "Cancel",
                    false,
                    cx.listener(|this, _, window, cx| this.close_overlay(window, cx)),
                ))
                .child(header_button(
                    "confirm-create-library",
                    "Create",
                    false,
                    cx.listener(move |this, _, _, cx| {
                        let name = input.read(cx).text().to_owned();
                        this.submit_create_library(&name);
                        cx.notify();
                    }),
                ))
                .into_any_element(),
        ]
    }

    fn render_join_library_modal_body(
        &self,
        input: Entity<TextInput>,
        cx: &mut Context<Self>,
    ) -> Vec<gpui::AnyElement> {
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
            input.clone().into_any_element(),
            div()
                .flex()
                .justify_end()
                .gap_2()
                .child(header_button(
                    "cancel-join-library",
                    "Cancel",
                    false,
                    cx.listener(|this, _, window, cx| this.close_overlay(window, cx)),
                ))
                .child(if self.joining == JoiningViewModel::Pairing {
                    // Pairing takes a moment; not a second time meanwhile.
                    div()
                        .px(px(12.))
                        .py(px(8.))
                        .text_color(t.text_muted)
                        .child("Joining…")
                        .into_any_element()
                } else {
                    header_button(
                        "confirm-join-library",
                        "Join",
                        false,
                        cx.listener(move |this, _, _, cx| {
                            let code = input.read(cx).text().to_owned();
                            this.submit_join_library(&code);
                            cx.notify();
                        }),
                    )
                })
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
                    h_flex()
                        .id("browse-filesystem")
                        .gap_2()
                        .py(px(8.))
                        .px(px(8.))
                        .cursor_pointer()
                        .rounded_sm()
                        .hover(|style| style.bg(theme().bg_muted))
                        .text_color(t.text_muted)
                        .child(icon(Icon::FolderOpen, 20., t.text_muted))
                        .child("Browse for music or playlists…")
                        .on_click(cx.listener(|this, _, _window, cx| {
                            this.import_state = ImportState::PickingPath;
                            cx.notify();

                            let receiver = cx.prompt_for_paths(PathPromptOptions {
                                files: true,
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
                                        tape_import_export::scan(&scan_path)
                                            .map(|plan| {
                                                (
                                                    plan.sources.len(),
                                                    plan.playlists.len(),
                                                    plan.problems.len(),
                                                )
                                            })
                                            .unwrap_or((0, 0, 1))
                                    });

                                    cx.spawn(async move |this, cx| {
                                        let (audio_files, playlists, problems) = scan_task.await;
                                        let _ = this.update(cx, |this, cx| {
                                            this.import_state = ImportState::Preview {
                                                path,
                                                audio_files,
                                                playlists,
                                                problems,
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
                playlists,
                problems,
            } => {
                let audio_files = *audio_files;
                let path_display = path.display().to_string();
                let import_path = path.clone();

                children.push(
                    v_flex()
                        .gap_2()
                        .child(
                            div()
                                .text_sm()
                                .text_color(t.text_secondary)
                                .child(path_display),
                        )
                        .child(div().text_sm().child(format!(
                            "{} audio file{}, {} playlist{} found{}",
                            audio_files,
                            if audio_files == 1 { "" } else { "s" },
                            playlists,
                            if *playlists == 1 { "" } else { "s" },
                            if *problems > 0 {
                                format!("; {problems} problems to report")
                            } else {
                                String::new()
                            }
                        )))
                        .into_any_element(),
                );

                if audio_files > 0 || *playlists > 0 || *problems > 0 {
                    children.push(
                        div()
                            .flex()
                            .gap_2()
                            .child(header_button(
                                "confirm-import",
                                "Import",
                                false,
                                cx.listener(move |this, _, _, cx| {
                                    this.import_state = ImportState::Importing {
                                        path: import_path.clone(),
                                    };
                                    cx.notify();
                                    let path = import_path.clone();
                                    // The import runs in the background; the
                                    // modal follows it until it is closed.
                                    this.dispatch(AppCommand::Imports(ImportCommand::ImportPath(
                                        path,
                                    )));
                                }),
                            ))
                            .child(header_button(
                                "cancel-import-preview",
                                "Pick another file or folder",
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
                            .child("No audio files or playlists found.")
                            .into_any_element(),
                    );
                    children.push(header_button(
                        "pick-another-folder",
                        "Pick another file or folder",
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
                    v_flex()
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
                        v_flex()
                            .id("import-problems")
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
                    header_button(
                        "cancel-import",
                        "Stop importing",
                        false,
                        cx.listener(|this, _, _, cx| {
                            this.dispatch(AppCommand::Imports(ImportCommand::CancelImports));
                            cx.notify();
                        }),
                    )
                } else {
                    header_button(
                        "close-import",
                        "Close",
                        false,
                        cx.listener(|this, _, window, cx| this.close_overlay(window, cx)),
                    )
                });
            }
        }

        children
    }
}
