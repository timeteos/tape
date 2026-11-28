//! Library setup and import dialogs with selectable instructions and progress.

use gpui::prelude::*;
use gpui::{
    AnyElement, Context, ElementId, Entity, PathPromptOptions, SharedString, Window, div, px,
};

use tape_app::{
    AppCommand, ErrorNotice, ImportCommand, ImportProgressPhase, JoiningViewModel,
    OnboardingCommand,
};

use crate::components::selectable_text::selectable_text;
use crate::components::text_input::{Edited, TextInput};
use crate::components::ui::{
    OnClick, card, dialog_footer, dialog_header, h_flex, icon, modal_layer, primary_button,
    secondary_button, v_flex,
};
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
                self.local_error = None;
                self.status_view.last_error = None;
                let name = self.app_shell.config().library_name.clone();
                LibraryOnboarding::Create(cx.new(|cx| TextInput::new(name, cx)))
            }
            LibraryOnboardingModal::JoinLibrary => {
                self.local_error = None;
                self.status_view.last_error = None;
                let input = cx.new(|cx| {
                    let mut input = TextInput::new("", cx);
                    input.set_placeholder("XXXX-XXXX-XXXX");
                    input
                });
                // A code is upper case letters, digits and dashes.
                let subscription =
                    cx.subscribe(&input, |this, input: Entity<TextInput>, _: &Edited, cx| {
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
                        if this.local_error.is_some() || this.status_view.last_error.is_some() {
                            this.local_error = None;
                            this.status_view.last_error = None;
                            cx.notify();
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
            LibraryOnboarding::Join { input, .. } => {
                let input = input.clone();
                let idle = self.joining == JoiningViewModel::Idle;
                let submit: Option<OnClick> = idle.then(|| -> OnClick {
                    Box::new(cx.listener({
                        let input = input.clone();
                        move |this, _, _, cx| {
                            let code = input.read(cx).text().to_owned();
                            this.submit_join_library(&code);
                            cx.notify();
                        }
                    }))
                });
                let notice = idle
                    .then(|| self.onboarding_error_notice("Incomplete pairing code"))
                    .flatten();
                (
                        "Join a library",
                        v_flex()
                            .gap_3()
                            .child(div().text_color(t.text_muted).child(selectable_text(
                                "join-library-help",
                                "On a device that has the library, open the library info and choose \
                                 \"Add a device\", then type the code it shows. Both devices must be on \
                                 the same network.",
                            )))
                            .child(input)
                            .when_some(notice, |this, notice| {
                                this.child(error_note(notice.title, notice.detail))
                            })
                            .into_any_element(),
                        vec![
                            cancel(),
                            primary_button(
                                "confirm-join-library",
                                if submit.is_some() { "Join" } else { "Joining…" },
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
        let card = card(460.)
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
        modal_layer("library-onboarding-modal-backdrop", card, None)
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
                        .child(
                            div()
                                .min_w_0()
                                .truncate()
                                .child("Browse for music, playlists, or tag images…"),
                        )
                        .on_click(cx.listener(|this, _, _window, cx| {
                            this.import_state = ImportState::PickingPath;
                            this.ui_generation += 1;
                            let generation = this.ui_generation;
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
                                            if this.ui_generation == generation {
                                                this.import_state = ImportState::Idle;
                                                cx.notify();
                                            }
                                        });
                                        return;
                                    }
                                };

                                let Some(path) = paths.into_iter().next() else {
                                    let _ = this.update(cx, |this, cx| {
                                        if this.ui_generation == generation {
                                            this.import_state = ImportState::Idle;
                                            cx.notify();
                                        }
                                    });
                                    return;
                                };

                                let _ = this.update(cx, |this, cx| {
                                    if this.ui_generation != generation {
                                        return;
                                    }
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
                                                    plan.tag_image_count(),
                                                    plan.problems.len(),
                                                )
                                            })
                                            .unwrap_or((0, 0, 0, 1))
                                    });

                                    cx.spawn(async move |this, cx| {
                                        let (audio_files, playlists, tag_images, problems) =
                                            scan_task.await;
                                        let _ = this.update(cx, |this, cx| {
                                            if this.ui_generation != generation {
                                                return;
                                            }
                                            this.import_state = ImportState::Preview {
                                                path,
                                                audio_files,
                                                playlists,
                                                tag_images,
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
                        .child(selectable_text(
                            "import-waiting",
                            "Waiting for file selection...",
                        ))
                        .into_any_element(),
                );
            }
            ImportState::Scanning { path } => {
                children.push(
                    div()
                        .text_color(t.text_muted)
                        .truncate()
                        .child(selectable_text(
                            "import-scanning",
                            format!("Scanning {}...", path.display()),
                        ))
                        .into_any_element(),
                );
            }
            ImportState::Preview {
                path,
                audio_files,
                playlists,
                tag_images,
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
                        .into_any_element(),
                );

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
                                path: import_path.clone(),
                            };
                            this.dispatch(AppCommand::Imports(ImportCommand::ImportPath(
                                import_path.clone(),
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
                                "No audio files, playlists, or tag images found.",
                            ))
                            .into_any_element(),
                    );
                    buttons.push(cancel());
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
                        if progress.tag_images_imported > 0 {
                            label.push_str(&format!(
                                ", {} tag image{} restored",
                                progress.tag_images_imported,
                                plural(progress.tag_images_imported)
                            ));
                        }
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
                                .truncate()
                                .child(selectable_text(
                                    "import-from",
                                    format!("Importing from {}...", path.display()),
                                )),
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
                                .child(selectable_text("import-progress", progress_label)),
                        )
                        .into_any_element(),
                );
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
