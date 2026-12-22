//! The import's button in the window header and its popover: the files of
//! the import running, then the measuring of the volume that follows (ADR
//! 0007), each with a bar in the style of the downloads'.

use std::path::PathBuf;

use gpui::prelude::*;
use gpui::{Context, ElementId, SharedString, div, px};
use tape_app::{AppCommand, ImportCommand, ImportProgressPhase, ImportProgressViewModel};

use crate::components::progress::{fraction, progress_bar, progress_count, progress_ring};
use crate::components::selectable_text::selectable_text;
use crate::components::ui::{anchored_menu, icon, link_button, v_flex};
use crate::components::window_header::{
    header_popover, header_popover_footer, header_progress_button,
};
use crate::icons::Icon;
use crate::root::{Overlay, TapeRoot};
use crate::theme::theme;

impl TapeRoot {
    /// The import running, if one is.
    pub(crate) fn running_import(&self) -> Option<&ImportProgressViewModel> {
        self.status_view.import.as_ref().filter(|import| {
            matches!(
                import.phase,
                ImportProgressPhase::Listing | ImportProgressPhase::Importing
            )
        })
    }

    /// Whether the header shows the import's button: an import runs, or the
    /// volume is being measured.
    pub(crate) fn shows_import_button(&self) -> bool {
        self.running_import().is_some() || self.status_view.measuring.is_some()
    }

    /// The import's button: the files' progress in the accent, else the
    /// measuring's in a neutral tone, around the import's folder.
    pub(crate) fn render_import_button(&self, cx: &mut Context<Self>) -> gpui::AnyElement {
        let t = theme();
        let import = self.running_import();
        let measuring = self.status_view.measuring;
        let ring = match (import, measuring) {
            (Some(import), _) => progress_ring(18., Some(files_share(import)), t.accent),
            (None, Some(progress)) => progress_ring(
                18.,
                Some(fraction(progress.done as u64, progress.total as u64)),
                t.icon_muted,
            ),
            (None, None) => progress_ring(18., Some(1.0), t.icon_muted),
        };
        let mut lines: Vec<SharedString> = Vec::new();
        if let Some(import) = import {
            lines.push(match import.total {
                Some(total) => format!("{} of {total} files", import.done).into(),
                None => "Looking for files".into(),
            });
        }
        if let Some(progress) = measuring {
            lines
                .push(format!("Measuring volume — {} of {}", progress.done, progress.total).into());
        }
        header_progress_button(
            "header-import",
            ring.into_any_element(),
            // The folder's tab makes its body, and the plus in it, sit low:
            // 1px up centers them in the ring.
            div().pb(px(1.)).child(icon(Icon::FolderPlus, 10., t.icon)),
            ("Import", lines),
            matches!(self.overlays.last(), Some(Overlay::Import(_))),
            Overlay::Import,
            cx,
        )
        .into_any_element()
    }

    /// A small menu under the import's button: the files of the import and
    /// what came of them, then the measuring; stopping the import.
    pub(crate) fn render_import_popover(
        &self,
        position: gpui::Point<gpui::Pixels>,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        let t = theme();
        let import = self.running_import();

        let files =
            import.map(|import| {
                v_flex()
                    .gap(px(5.))
                    .child(div().text_xs().text_color(t.text_muted).truncate().child(
                        selectable_text(
                            "import-popover-from",
                            format!("From {}", import_paths_label(&import.paths)),
                        ),
                    ))
                    .child(import_progress("import-popover", Some(import)))
            });

        let measuring = self.status_view.measuring.map(|progress| {
            v_flex()
                .gap(px(5.))
                .child(progress_count(
                    "Measuring volume",
                    t.text_muted,
                    progress.done,
                    progress.total,
                ))
                .child(progress_bar(
                    3.,
                    fraction(progress.done as u64, progress.total as u64),
                    t.text_faint,
                ))
        });

        let footer = import.is_some().then(|| {
            header_popover_footer(link_button(
                "import-popover-stop",
                "Stop importing",
                Some(Box::new(cx.listener(|this, _, _, cx| {
                    this.dispatch(AppCommand::Imports(ImportCommand::CancelImports));
                    cx.notify();
                }))),
            ))
        });

        let card = header_popover("import-popover", footer.is_some())
            .child(
                div()
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .child("Import"),
            )
            .children(files)
            .children(measuring)
            .children(footer);
        anchored_menu(
            position,
            card,
            cx.listener(|this, _: &gpui::MouseDownEvent, window, cx| {
                this.close_overlay(window, cx)
            }),
        )
    }
}

/// An import's progress as the downloads' tracks: what it counts and how
/// far, the bar, then what came of the files in small. `None` before the
/// import has said anything.
pub(crate) fn import_progress(
    id: &'static str,
    import: Option<&ImportProgressViewModel>,
) -> gpui::Div {
    let t = theme();
    let phase = match import.map(|import| import.phase) {
        None => "Preparing import",
        Some(ImportProgressPhase::Listing) => "Looking for files",
        Some(ImportProgressPhase::Importing) => "Files",
        Some(ImportProgressPhase::Finished) => "Done",
        Some(ImportProgressPhase::Cancelled) => "Stopped",
    };
    let counts = import.and_then(|import| import.total.map(|total| (import.done, total)));
    v_flex()
        .gap(px(5.))
        .child(match counts {
            Some((done, total)) => progress_count(phase, t.text_primary, done, total),
            None => div().text_color(t.text_primary).child(phase),
        })
        .child(progress_bar(4., import.map_or(0.0, files_share), t.accent))
        .children(import.map(|import| {
            div()
                .text_xs()
                .text_color(t.text_faint)
                .child(selectable_text(
                    ElementId::from((id, 1usize)),
                    results(import),
                ))
        }))
}

fn files_share(import: &ImportProgressViewModel) -> f32 {
    fraction(import.done as u64, import.total.unwrap_or(0) as u64)
}

/// Short display label for one or more imported paths.
pub(crate) fn import_paths_label(paths: &[PathBuf]) -> String {
    match paths {
        // Music being shared (ADR 0019).
        [] => "another device".to_owned(),
        [only] => only.display().to_string(),
        [first, rest @ ..] => {
            let name = first
                .file_name()
                .map(|name| name.to_string_lossy().into_owned())
                .unwrap_or_else(|| first.display().to_string());
            format!("{name} and {} more", rest.len())
        }
    }
}

/// "12 tracks imported, 3 already in the library, 1 failed".
fn results(import: &ImportProgressViewModel) -> String {
    let plural = |count: usize| if count == 1 { "" } else { "s" };
    let mut text = format!(
        "{} track{} imported",
        import.imported,
        plural(import.imported)
    );
    if import.tag_images_imported > 0 {
        text.push_str(&format!(
            ", {} tag image{} restored",
            import.tag_images_imported,
            plural(import.tag_images_imported)
        ));
    }
    if import.already_there > 0 {
        text.push_str(&format!(
            ", {} already in the library",
            import.already_there
        ));
    }
    if import.unsupported > 0 {
        text.push_str(&format!(", {} not supported", import.unsupported));
    }
    if import.failed > 0 {
        text.push_str(&format!(", {} failed", import.failed));
    }
    text
}
