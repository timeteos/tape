//! Library setup and import dialogs with selectable instructions and progress.

use std::path::PathBuf;

use gpui::prelude::*;
use gpui::{
    AnyElement, App, Context, ElementId, Entity, ExternalPaths, Focusable, PathPromptOptions,
    SharedString, Window, div, px,
};

use tape_app::{
    AppCommand, ErrorNotice, ImportCommand, ImportProgressPhase, JoiningViewModel,
    OnboardingCommand,
};

use tape_core::import::{ImportError, ImportPlan};
use tape_network::pairing_code::DEFAULT_LENGTH;

use crate::components::imports::{import_paths_label, import_progress};
use crate::components::selectable_text::{emphasized_text, selectable_text};
use crate::components::text_input::{Backspace, Delete, Edited, TextInput};
use crate::components::ui::{
    OnClick, card, dialog_footer, dialog_header, h_flex, icon, modal_layer, modal_layer_with_drop,
    primary_button, secondary_button, v_flex,
};
use crate::icons::Icon;
use crate::root::overlays::{LibraryOnboarding, Overlay};
use crate::root::{ImportState, LibraryOnboardingModal, TapeRoot};
use crate::theme::theme;

const CODE_BLOCK_LENGTH: usize = 4;

pub(crate) fn pairing_code(inputs: &[Entity<TextInput>; 3], cx: &App) -> Option<String> {
    let mut code = String::with_capacity(DEFAULT_LENGTH);
    for input in inputs {
        let input = input.read(cx);
        if input.is_composing() || input.text().len() != CODE_BLOCK_LENGTH {
            return None;
        }
        code.push_str(input.text());
    }
    Some(code)
}

fn pairing_code_block(
    input: &Entity<TextInput>,
    previous: Option<&Entity<TextInput>>,
) -> impl IntoElement {
    let block = div().flex_none().child(input.clone());
    if let Some(previous) = previous {
        let current = input.clone();
        let previous = previous.clone();
        let delete_previous = move |window: &mut Window, cx: &mut App| {
            let field = current.read(cx);
            if field.text().is_empty() && !field.is_composing() {
                cx.stop_propagation();
                previous.read(cx).focus_handle(cx).focus(window, cx);
                previous.update(cx, |input, cx| input.delete_last_character(window, cx));
            }
        };
        block
            .capture_action({
                let delete_previous = delete_previous.clone();
                move |_: &Backspace, window, cx| delete_previous(window, cx)
            })
            .capture_action(move |_: &Delete, window, cx| delete_previous(window, cx))
    } else {
        block
    }
}

impl TapeRoot {
    pub(crate) fn open_library_onboarding_modal(
        &mut self,
        modal: LibraryOnboardingModal,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let onboarding = match modal {
            LibraryOnboardingModal::CreateLibrary => {
                self.local_error = None;
                self.status_view.last_error = None;
                LibraryOnboarding::Create(cx.new(|cx| {
                    let mut input = TextInput::new("", cx);
                    input.set_placeholder("Library name");
                    input
                }))
            }
            LibraryOnboardingModal::JoinLibrary => {
                self.local_error = None;
                self.status_view.last_error = None;
                let inputs = std::array::from_fn(|_| {
                    cx.new(|cx| {
                        let mut input = TextInput::new("", cx)
                            .with_monospace_columns(CODE_BLOCK_LENGTH)
                            .centered();
                        input.set_placeholder("XXXX");
                        input
                    })
                });
                let subscriptions = inputs.each_ref().map(|input| {
                    cx.subscribe_in(input, window, |this, input, _: &Edited, window, cx| {
                        this.edit_pairing_code(input, window, cx);
                    })
                });
                LibraryOnboarding::Join {
                    inputs,
                    _subscriptions: subscriptions,
                }
            }
            LibraryOnboardingModal::ImportMusic => LibraryOnboarding::Import,
        };
        self.open_overlay(Overlay::LibraryOnboarding(onboarding), window, cx);
    }

    fn edit_pairing_code(
        &mut self,
        input: &Entity<TextInput>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(Overlay::LibraryOnboarding(LibraryOnboarding::Join { inputs, .. })) =
            self.overlays.last()
        else {
            return;
        };
        let Some(index) = inputs.iter().position(|block| block == input) else {
            return;
        };
        let field = input.read(cx);
        if field.is_composing() {
            cx.notify();
            return;
        }

        let advance = field.focus_handle(cx).is_focused(window);
        let code: String = field
            .text()
            .chars()
            .filter(char::is_ascii_alphanumeric)
            .take((inputs.len() - index) * CODE_BLOCK_LENGTH)
            .map(|c| c.to_ascii_uppercase())
            .collect();
        let mut remaining = code.as_str();
        for block in &inputs[index..] {
            let (text, rest) = remaining.split_at(remaining.len().min(CODE_BLOCK_LENGTH));
            if block.read(cx).text() != text {
                block.update(cx, |block, cx| block.set_text(text.to_owned(), cx));
            }
            if rest.is_empty() {
                break;
            }
            remaining = rest;
        }
        if advance && code.len() >= CODE_BLOCK_LENGTH {
            let next = (index + code.len() / CODE_BLOCK_LENGTH).min(inputs.len() - 1);
            inputs[next].read(cx).focus_handle(cx).focus(window, cx);
        }

        self.local_error = None;
        self.status_view.last_error = None;
        cx.notify();
    }

    pub(crate) fn submit_join_library(&mut self, code: Option<String>) {
        if self.joining != JoiningViewModel::Idle {
            return;
        }
        let Some(code) = code else {
            self.local_error = Some("Type all 12 characters shown on the other device.".to_owned());
            return;
        };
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

    fn onboarding_error_notice(&self, local_title: &str) -> Option<ErrorNotice> {
        if let Some(detail) = &self.local_error {
            return Some(ErrorNotice {
                title: local_title.to_owned(),
                detail: detail.clone(),
                wrong_code: false,
            });
        }
        self.status_view
            .last_error
            .as_ref()
            .map(tape_app::AppError::onboarding_notice)
    }

    pub(crate) fn render_library_onboarding_modal(
        &self,
        onboarding: &LibraryOnboarding,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        let cancel = || {
            secondary_button(
                "cancel-library-onboarding",
                "Cancel",
                Some(Box::new(cx.listener(|this, _, window, cx| {
                    this.close_overlay(window, cx)
                }))),
            )
        };
        let t = theme();
        let (title, body, buttons) = match onboarding {
            LibraryOnboarding::Create(input) => {
                let input = input.clone();
                let notice = self.onboarding_error_notice("Couldn't create library");
                (
                    "Create library",
                    v_flex()
                        .gap_3()
                        .child(div().text_color(t.text_muted).child(selectable_text(
                            "create-library-help",
                            "Choose the name shown for this library on your devices.",
                        )))
                        .child(input.clone())
                        .when_some(notice, |this, notice| {
                            this.child(error_note(notice.title, notice.detail))
                        })
                        .into_any_element(),
                    vec![
                        cancel(),
                        primary_button(
                            "confirm-create-library",
                            "Create",
                            Some(Box::new(cx.listener(move |this, _, _, cx| {
                                let name = input.read(cx).text().to_owned();
                                this.submit_create_library(&name);
                                cx.notify();
                            }))),
                        ),
                    ],
                )
            }
            LibraryOnboarding::Join { inputs, .. } => {
                let code = pairing_code(inputs, cx);
                let idle = self.joining == JoiningViewModel::Idle;
                let submit: Option<OnClick> = code.filter(|_| idle).map(|code| -> OnClick {
                    Box::new(cx.listener(move |this, _, _, cx| {
                        this.submit_join_library(Some(code.clone()));
                        cx.notify();
                    }))
                });
                let notice = idle
                    .then(|| self.onboarding_error_notice("Incomplete pairing code"))
                    .flatten();
                let fields =
                    h_flex()
                        .justify_center()
                        .gap_2()
                        .children(inputs.iter().enumerate().map(|(index, input)| {
                            let previous = index.checked_sub(1).map(|index| &inputs[index]);
                            pairing_code_block(input, previous)
                        }));
                (
                    "Join a library",
                    v_flex()
                        .gap_3()
                        .text_sm()
                        .text_color(t.text_muted)
                        // The wording of the phone's setup screen.
                        .child(emphasized_text(
                            "join-library-help",
                            &[
                                "On a device that already has your library, open ",
                                "Library\u{a0}Info",
                                " and choose ",
                                "Add\u{a0}a\u{a0}device",
                                ", then type the code here. Both devices must be on the ",
                                "same\u{a0}network",
                                ".",
                            ],
                        ))
                        .child(
                            v_flex()
                                .gap_2()
                                .child(
                                    div()
                                        .text_center()
                                        .text_color(t.text_primary)
                                        .font_weight(gpui::FontWeight::SEMIBOLD)
                                        .child("Pairing code"),
                                )
                                .child(fields)
                                .child(div().text_xs().text_center().child(selectable_text(
                                    "join-library-encoding",
                                    "Crockford Base32 — accepts O as 0, I or L as 1.",
                                ))),
                        )
                        .when_some(notice, |this, notice| {
                            this.child(error_note(notice.title, notice.detail))
                        })
                        .into_any_element(),
                    vec![
                        cancel(),
                        primary_button(
                            "confirm-join-library",
                            if idle { "Join library" } else { "Joining…" },
                            submit,
                        ),
                    ],
                )
            }
            LibraryOnboarding::Import => {
                let (body, buttons) = self.render_import_music_modal_body(cx, cancel);
                (
                    "Import music",
                    v_flex().gap_3().children(body).into_any_element(),
                    buttons,
                )
            }
        };
        let is_import = matches!(onboarding, LibraryOnboarding::Import);
        let accepts_drop = is_import
            && !self.is_import_running()
            && matches!(
                self.import_state,
                ImportState::Idle | ImportState::Preview { .. } | ImportState::Importing { .. }
            );
        let card = card(if is_import { 560. } else { 460. })
            .when(accepts_drop, |card| {
                card.when(!matches!(self.import_state, ImportState::Idle), |card| {
                    card.drag_over::<ExternalPaths>(|style, _, _, _| {
                        style.border_color(theme().accent)
                    })
                })
                .on_drop(cx.listener(|this, paths: &ExternalPaths, _, cx| {
                    this.scan_import_paths(paths.paths().to_vec(), cx);
                }))
            })
            .child(dialog_header(title, None::<&str>, None))
            .child(
                div()
                    .id("onboarding-body")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .child(body),
            )
            .child(dialog_footer(None, buttons));
        if accepts_drop {
            modal_layer_with_drop(
                "library-onboarding-modal-backdrop",
                card,
                None,
                cx.listener(|this, paths: &ExternalPaths, _, cx| {
                    this.scan_import_paths(paths.paths().to_vec(), cx);
                }),
            )
        } else {
            modal_layer("library-onboarding-modal-backdrop", card, None)
        }
    }

    /// Opens the Import music modal (if needed) and scans `paths` dropped from
    /// the operating system, ignoring files inside Tape's own files folder.
    pub(crate) fn import_dropped_paths(
        &mut self,
        paths: Vec<PathBuf>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        log::debug!("window external drop received {} path(s)", paths.len());
        if self.app_mode != tape_app::TapeMode::App || !self.status_view.can_import {
            return;
        }
        let paths = self.filter_external_import_paths(paths);
        if paths.is_empty() {
            return;
        }
        if self.is_import_running() {
            self.show_toast("An import is already in progress.".into(), true, cx);
            return;
        }
        if !matches!(
            self.overlays.last(),
            Some(Overlay::LibraryOnboarding(LibraryOnboarding::Import))
        ) {
            self.open_library_onboarding_modal(LibraryOnboardingModal::ImportMusic, window, cx);
        }
        self.scan_import_paths(paths, cx);
    }

    fn is_import_running(&self) -> bool {
        match self.status_view.import.as_ref() {
            Some(progress) => matches!(
                progress.phase,
                ImportProgressPhase::Listing | ImportProgressPhase::Importing
            ),
            None => matches!(self.import_state, ImportState::Importing { .. }),
        }
    }

    /// Drop any path inside Tape's own files directory (e.g. an outbound drag
    /// dropped back on the app window).
    fn filter_external_import_paths(&self, paths: Vec<PathBuf>) -> Vec<PathBuf> {
        let app_files = self
            .files_dir
            .current
            .canonicalize()
            .unwrap_or_else(|_| self.files_dir.current.clone());
        paths
            .into_iter()
            .filter(|path| {
                let candidate = path.canonicalize().unwrap_or_else(|_| path.clone());
                !candidate.starts_with(&app_files)
            })
            .collect()
    }

    /// Scans `paths` in the background and moves the Import modal to `Preview`.
    pub(crate) fn scan_import_paths(&mut self, paths: Vec<PathBuf>, cx: &mut Context<Self>) {
        log::debug!("scanning {} dropped/selected import path(s)", paths.len());
        let paths = self.filter_external_import_paths(paths);
        if paths.is_empty() {
            if matches!(self.import_state, ImportState::PickingPath) {
                self.import_state = ImportState::Idle;
                self.show_toast(
                    "Choose files outside the app's own files folder.".into(),
                    true,
                    cx,
                );
                cx.notify();
            }
            return;
        }
        if self.is_import_running() {
            self.show_toast("An import is already in progress.".into(), true, cx);
            return;
        }
        self.ui_generation += 1;
        let generation = self.ui_generation;
        self.import_state = ImportState::Scanning {
            paths: paths.clone(),
        };
        cx.notify();

        let scan_task = cx.background_spawn(async move {
            let plan = tape_import_export::scan(&paths);
            preview(paths, plan)
        });

        cx.spawn(async move |this, cx| {
            let preview = scan_task.await;
            let _ = this.update(cx, |this, cx| {
                if this.ui_generation != generation {
                    return;
                }
                this.import_state = preview;
                cx.notify();
            });
        })
        .detach();
    }

    fn pick_import_paths(&mut self, directories: bool, cx: &mut Context<Self>) {
        self.import_state = ImportState::PickingPath;
        self.ui_generation += 1;
        let generation = self.ui_generation;
        cx.notify();

        let receiver = cx.prompt_for_paths(PathPromptOptions {
            files: !directories,
            directories,
            multiple: true,
            prompt: None,
        });

        cx.spawn(async move |this, cx| {
            let result = receiver.await;
            let paths = match result {
                Ok(Ok(Some(paths))) if !paths.is_empty() => paths,
                _ => {
                    let _ = this.update(cx, |this, cx| {
                        if this.ui_generation == generation {
                            this.import_state = ImportState::Idle;
                            cx.notify();
                        }
                    });
                    return;
                }
            };
            let _ = this.update(cx, |this, cx| {
                if this.ui_generation == generation {
                    this.scan_import_paths(paths, cx);
                }
            });
        })
        .detach();
    }

    fn render_import_music_modal_body(
        &self,
        cx: &Context<Self>,
        cancel: impl Fn() -> AnyElement,
    ) -> (Vec<AnyElement>, Vec<AnyElement>) {
        let t = theme();
        let mut children = Vec::new();
        let mut buttons = Vec::new();

        match &self.import_state {
            ImportState::Idle => {
                children.push(
                    import_dropzone_box("import-dropzone", t.border_modal)
                        .gap_3()
                        .drag_over::<ExternalPaths>(|style, _, _, _| {
                            style
                                .border_2()
                                .border_color(theme().accent)
                                .bg(theme().ghost_selected)
                        })
                        .child(icon(Icon::FolderPlus, 28., t.icon_muted))
                        .child(
                            v_flex()
                                .items_center()
                                .gap_1()
                                .child(
                                    div()
                                        .text_sm()
                                        .font_weight(gpui::FontWeight::SEMIBOLD)
                                        .text_color(t.text_primary)
                                        .child("Drag and drop music here"),
                                )
                                .child(
                                    div()
                                        .text_xs()
                                        .text_color(t.text_muted)
                                        .child("Audio files, folders, playlists, or tag images"),
                                ),
                        )
                        .child(
                            h_flex()
                                .gap_2()
                                .pt(px(4.))
                                .child(secondary_button(
                                    "browse-import-files",
                                    "Choose files…",
                                    Some(Box::new(cx.listener(|this, _, _, cx| {
                                        this.pick_import_paths(false, cx);
                                    }))),
                                ))
                                .child(secondary_button(
                                    "browse-import-folders",
                                    "Choose folders…",
                                    Some(Box::new(cx.listener(|this, _, _, cx| {
                                        this.pick_import_paths(true, cx);
                                    }))),
                                )),
                        )
                        .into_any_element(),
                );
            }
            ImportState::PickingPath => {
                children.push(
                    import_dropzone_box("import-picking-zone", t.border)
                        .gap_2()
                        .child(icon(Icon::FolderOpen, 24., t.icon_muted))
                        .child(div().text_color(t.text_muted).child(selectable_text(
                            "import-waiting",
                            "Waiting for file selection…",
                        )))
                        .into_any_element(),
                );
            }
            ImportState::Scanning { paths } => {
                children.push(
                    import_dropzone_box("import-scanning-zone", t.border)
                        .gap_2()
                        .child(
                            div()
                                .max_w_full()
                                .text_color(t.text_muted)
                                .truncate()
                                .child(selectable_text(
                                    "import-scanning",
                                    format!("Scanning {}…", import_paths_label(paths)),
                                )),
                        )
                        .into_any_element(),
                );
            }
            ImportState::Preview {
                paths,
                audio_files,
                playlists,
                tag_images,
                problems,
                unsupported,
            } => {
                let audio_files = *audio_files;
                let path_display = import_paths_label(paths);
                let import_paths = paths.clone();

                children.push(
                    v_flex()
                        .gap_2()
                        .child(
                            div()
                                .text_sm()
                                .text_color(t.text_secondary)
                                .truncate()
                                .child(selectable_text("import-preview-path", path_display)),
                        )
                        .child(div().text_sm().child(selectable_text(
                            "import-preview-counts",
                            format!(
                                "{} audio file{}, {} playlist{}, {} tag image{} found{}",
                                audio_files,
                                if audio_files == 1 { "" } else { "s" },
                                playlists,
                                if *playlists == 1 { "" } else { "s" },
                                tag_images,
                                if *tag_images == 1 { "" } else { "s" },
                                if *problems > 0 {
                                    format!("; {problems} problems to report")
                                } else {
                                    String::new()
                                }
                            ),
                        )))
                        .child(
                            div().text_xs().text_color(t.text_faint).child(
                                "You can also drop more files here to replace this selection.",
                            ),
                        )
                        .into_any_element(),
                );
                children.extend(unsupported_notice(unsupported));

                let found = audio_files > 0 || *playlists > 0 || *tag_images > 0;
                if found {
                    buttons.push(cancel());
                }
                buttons.push(secondary_button(
                    "pick-another-import",
                    "Pick another…",
                    Some(Box::new(cx.listener(|this, _, _, cx| {
                        this.import_state = ImportState::Idle;
                        cx.notify();
                    }))),
                ));
                if found {
                    buttons.push(primary_button(
                        "confirm-import",
                        "Import",
                        Some(Box::new(cx.listener(move |this, _, _, cx| {
                            this.import_state = ImportState::Importing {
                                paths: import_paths.clone(),
                            };
                            this.dispatch(AppCommand::Imports(ImportCommand::ImportPaths(
                                import_paths.clone(),
                            )));
                            cx.notify();
                        }))),
                    ));
                } else {
                    children.push(
                        div()
                            .text_color(t.text_muted)
                            .child(selectable_text(
                                "import-nothing-found",
                                if unsupported.is_empty() {
                                    "No audio files, playlists, or tag images found."
                                } else {
                                    "Nothing here can be imported."
                                },
                            ))
                            .into_any_element(),
                    );
                    buttons.push(cancel());
                }
            }
            ImportState::Importing { paths } => {
                let progress = self.status_view.import.as_ref();
                let running = self.is_import_running();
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
                children.push(
                    div()
                        .text_color(t.text_muted)
                        .truncate()
                        .child(selectable_text(
                            "import-from",
                            format!("Importing from {}", import_paths_label(paths)),
                        ))
                        .into_any_element(),
                );
                children.push(import_progress("import-progress", progress).into_any_element());
                if !problems.is_empty() {
                    children.push(
                        v_flex()
                            .gap_1()
                            .text_xs()
                            .text_color(t.text_muted)
                            .children(problems.into_iter().enumerate().map(|(index, problem)| {
                                div()
                                    .truncate()
                                    .child(selectable_text(("import-problem", index), problem))
                            }))
                            .into_any_element(),
                    );
                }
                let close: OnClick =
                    Box::new(cx.listener(|this, _, window, cx| this.close_overlay(window, cx)));
                if running {
                    // Closing the modal leaves the import running.
                    buttons.push(secondary_button(
                        "cancel-import",
                        "Stop importing",
                        Some(Box::new(cx.listener(|this, _, _, cx| {
                            this.dispatch(AppCommand::Imports(ImportCommand::CancelImports));
                            cx.notify();
                        }))),
                    ));
                    buttons.push(secondary_button("close-import", "Close", Some(close)));
                } else {
                    buttons.push(primary_button("close-import", "Done", Some(close)));
                }
            }
        }
        if buttons.is_empty() {
            buttons.push(cancel());
        }
        (children, buttons)
    }
}

/// Shared frame for the Import music modal's drop / picker / scanning box.
fn import_dropzone_box(id: &'static str, border: gpui::Rgba) -> gpui::Stateful<gpui::Div> {
    v_flex()
        .id(id)
        .w_full()
        .h(px(210.))
        .px(px(24.))
        .py(px(20.))
        .items_center()
        .justify_center()
        .rounded_md()
        .bg(theme().bg_panel)
        .border_1()
        .border_color(border)
}

/// The preview of an import from what its scan found; a scan that failed
/// is one problem.
fn preview(paths: Vec<PathBuf>, plan: Result<ImportPlan, ImportError>) -> ImportState {
    let Ok(plan) = plan else {
        return ImportState::Preview {
            paths,
            audio_files: 0,
            playlists: 0,
            tag_images: 0,
            problems: 1,
            unsupported: Vec::new(),
        };
    };
    let mut unsupported: Vec<(&'static str, usize)> = Vec::new();
    for (_, format) in &plan.unsupported {
        match unsupported.iter_mut().find(|(name, _)| name == format) {
            Some((_, count)) => *count += 1,
            None => unsupported.push((format, 1)),
        }
    }
    unsupported.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(b.0)));
    ImportState::Preview {
        paths,
        audio_files: plan.sources.len(),
        playlists: plan.playlists.len(),
        tag_images: plan.tag_image_count(),
        problems: plan.problems.len(),
        unsupported,
    }
}

/// The audio files an import will leave out, in the warning colors:
/// "14 files will not be imported", then "Opus (12) and WMA (2) are not
/// supported." `None` if there are none.
fn unsupported_notice(unsupported: &[(&'static str, usize)]) -> Option<AnyElement> {
    let files: usize = unsupported.iter().map(|(_, count)| count).sum();
    if files == 0 {
        return None;
    }
    let t = theme();
    let formats: Vec<String> = unsupported
        .iter()
        .map(|(name, count)| format!("{name} ({count})"))
        .collect();
    let formats = match formats.split_last() {
        Some((last, [])) => format!("{last} is"),
        Some((last, rest)) => format!("{} and {last} are", rest.join(", ")),
        None => unreachable!("files > 0"),
    };
    Some(
        div()
            .flex()
            .items_start()
            .gap_2()
            .px(px(10.))
            .py(px(8.))
            .rounded_sm()
            .bg(t.warning_bg)
            .text_xs()
            .child(div().pt(px(1.)).child(icon(Icon::Warning, 14., t.warning)))
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .gap(px(2.))
                    .child(
                        div()
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .text_color(t.warning)
                            .child(selectable_text(
                                "import-unsupported-title",
                                format!(
                                    "{files} file{} will not be imported",
                                    if files == 1 { "" } else { "s" }
                                ),
                            )),
                    )
                    .child(div().text_color(t.text_secondary).child(selectable_text(
                        "import-unsupported-detail",
                        format!("{formats} not supported."),
                    ))),
            )
            .into_any_element(),
    )
}

/// A formatted error callout with an icon, bold title and selectable detail.
/// Its id is the call site, so two notes of one parent need two call sites.
#[track_caller]
pub(crate) fn error_note(
    title: impl Into<SharedString>,
    detail: impl Into<SharedString>,
) -> AnyElement {
    let t = theme();
    let id = ElementId::from(std::panic::Location::caller());
    div()
        .flex()
        .items_start()
        .gap_2()
        .px(px(10.))
        .py(px(8.))
        .rounded_sm()
        .border_1()
        .border_color(t.danger_border)
        .bg(t.error_bg)
        .text_xs()
        .child(
            div()
                .pt(px(1.))
                .child(icon(Icon::CircleAlert, 14., t.text_error)),
        )
        .child(
            v_flex()
                .flex_1()
                .min_w_0()
                .gap(px(2.))
                .child(
                    div()
                        .font_weight(gpui::FontWeight::SEMIBOLD)
                        .text_color(t.text_error)
                        .child(selectable_text((id.clone(), "title"), title.into())),
                )
                .child(
                    div()
                        .text_color(t.text_secondary)
                        .child(selectable_text((id, "detail"), detail.into())),
                ),
        )
        .into_any_element()
}
