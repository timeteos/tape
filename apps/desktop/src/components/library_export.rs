//! Desktop export state and folder selection.
//! The export dialog exposes its progress and result as selectable text.

use gpui::prelude::*;
use gpui::{Context, IntoElement, div, px, relative};

use crate::components::selectable_text::selectable_text;
use crate::components::ui::v_flex;
use crate::theme::theme;

use crate::root::TapeRoot;

/// The library export (`TapeApp::export_library`).
pub(crate) enum Export {
    Choosing,
    Running(std::path::PathBuf, tape_app::ExportProgress),
    Done(
        std::path::PathBuf,
        tape_app::AppResult<tape_app::ExportReport>,
    ),
}

impl Export {
    pub(crate) fn render(&self) -> impl IntoElement {
        let t = theme();
        let export = self;
        v_flex()
            .w_full()
            .text_xs()
            .text_color(t.text_muted)
            .gap_1()
            .child(selectable_text("export-message", export.message()))
            .when_some(
                match export {
                    Export::Running(_, progress) => Some(progress),
                    _ => None,
                },
                |container, progress| {
                    let fraction = if progress.total > 0 {
                        progress.processed as f32 / progress.total as f32
                    } else if progress.phase == tape_app::ExportPhase::Playlists {
                        1.
                    } else {
                        0.
                    };
                    container.child(
                        div().w_full().h(px(4.)).rounded_sm().bg(t.divider).child(
                            div()
                                .h_full()
                                .rounded_sm()
                                .bg(t.accent)
                                .w(relative(fraction.clamp(0., 1.))),
                        ),
                    )
                },
            )
    }

    /// What the Files section says of it.
    pub(crate) fn message(&self) -> String {
        match self {
            Self::Choosing => "Choose an export folder…".into(),
            Self::Running(folder, progress) => {
                let work = match progress.phase {
                    tape_app::ExportPhase::Preparing => "Preparing export…".to_owned(),
                    tape_app::ExportPhase::Tracks => format!(
                        "Exporting tracks: {} / {}",
                        progress.processed, progress.total
                    ),
                    tape_app::ExportPhase::Playlists => "Writing playlists…".to_owned(),
                };
                format!("{work} · {}", folder.display())
            }
            Self::Done(_, Err(error)) => format!("Export failed: {error}"),
            Self::Done(folder, Ok(report)) => {
                let mut text = format!(
                    "Exported {} tracks and {} playlists to {}.",
                    report.exported,
                    report.playlists,
                    folder.display()
                );
                if !report.missing.is_empty() {
                    text.push_str(&format!(
                        " {} not on this device, skipped: {}.",
                        report.missing.len(),
                        first_few(&report.missing)
                    ));
                }
                if !report.failed.is_empty() {
                    text.push_str(&format!(
                        " {} failed: {}.",
                        report.failed.len(),
                        first_few(&report.failed)
                    ));
                }
                text
            }
        }
    }
}

fn first_few(items: &[String]) -> String {
    let mut text = items.iter().take(3).cloned().collect::<Vec<_>>().join("; ");
    if items.len() > 3 {
        text.push_str(&format!("; and {} more", items.len() - 3));
    }
    text
}

impl TapeRoot {
    /// Asks for a folder, then exports the library into it.
    pub(crate) fn export_library(&mut self, cx: &mut Context<Self>) {
        if matches!(self.export, Some(Export::Choosing | Export::Running(..))) {
            return;
        }
        self.export = Some(Export::Choosing);
        cx.notify();
        let folder = cx.prompt_for_paths(gpui::PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some("Export".into()),
        });
        let app = self.app_shell.clone();
        cx.spawn(async move |this, cx| {
            let paths = match folder.await {
                Ok(Ok(Some(paths))) => paths,
                result => {
                    let _ = this.update(cx, |this, cx| {
                        this.export = match result {
                            Ok(Err(error)) => Some(Export::Done(
                                std::path::PathBuf::new(),
                                Err(tape_app::AppError::Failed(error.to_string())),
                            )),
                            _ => None,
                        };
                        cx.notify();
                    });
                    return;
                }
            };
            let Some(folder) = paths.into_iter().next() else {
                return;
            };
            let _ = this.update(cx, |this, cx| {
                this.export = Some(Export::Running(
                    folder.clone(),
                    tape_app::ExportProgress::default(),
                ));
                cx.notify();
            });
            let (updates, mut progress) =
                tokio::sync::watch::channel(tape_app::ExportProgress::default());
            let export = app.export_library(folder.clone(), move |progress| {
                updates.send_replace(progress);
            });
            let receive = async {
                while progress.changed().await.is_ok() {
                    let current = *progress.borrow_and_update();
                    let _ = this.update(cx, |this, cx| {
                        this.export = Some(Export::Running(folder.clone(), current));
                        cx.notify();
                    });
                }
            };
            let (report, ()) = tokio::join!(export, receive);
            let _ = this.update(cx, |this, cx| {
                this.export = Some(Export::Done(folder, report));
                cx.notify();
            });
        })
        .detach();
    }
}
