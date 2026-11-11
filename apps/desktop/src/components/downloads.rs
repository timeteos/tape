use gpui::prelude::*;
use gpui::{Context, SharedString, div, px, relative};
use tape_app::{AppCommand, CollectionFiles, DownloadPlan, DownloadScope};

use crate::components::file_status::fraction;
use crate::components::modal::modal_layer;
use crate::components::progress_ring::{half_disc, progress_ring};
use crate::components::tooltip::Tooltip;
use crate::helpers::format_bytes;
use crate::icons::Icon;
use crate::root::TapeRoot;
use crate::theme::theme;

/// "1 track", "3 tracks".
pub(crate) fn tracks_text(count: u32) -> String {
    if count == 1 {
        "1 track".to_owned()
    } else {
        format!("{count} tracks")
    }
}

/// Whether a download fits in the free space (unknown: it may).
fn fits(plan: &DownloadPlan) -> bool {
    plan.free_bytes.is_none_or(|free| plan.bytes <= free)
}

/// Where a collection's files stand, for its header.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum CollectionState {
    /// No track.
    Empty,
    /// Some files are not here: `to_download` tracks, `bytes` of files.
    Partial {
        local: u32,
        tracks: u32,
        to_download: u32,
        bytes: u64,
    },
    Downloading {
        downloading: u32,
        local: u32,
        tracks: u32,
        /// Of the collection's bytes, those here.
        fraction: f32,
    },
    AllHere {
        bytes: u64,
    },
}

pub(crate) fn collection_state(files: &CollectionFiles) -> CollectionState {
    if files.tracks == 0 {
        CollectionState::Empty
    } else if files.downloading > 0 {
        CollectionState::Downloading {
            downloading: files.downloading,
            local: files.local,
            tracks: files.tracks,
            fraction: fraction(files.local_bytes, files.bytes),
        }
    } else if files.local >= files.tracks {
        CollectionState::AllHere {
            bytes: files.local_bytes,
        }
    } else {
        CollectionState::Partial {
            local: files.local,
            tracks: files.tracks,
            to_download: files.tracks - files.local,
            bytes: files.bytes.saturating_sub(files.local_bytes),
        }
    }
}

impl TapeRoot {
    /// Downloads `scope`, or, if it does not fit in the free space, says so
    /// instead.
    pub(crate) fn request_download(&mut self, scope: DownloadScope, cx: &mut Context<Self>) {
        let app = self.app_shell.clone();
        cx.spawn(async move |this, cx| {
            let plan = app.plan_download(scope.clone()).await;
            let _ = this.update(cx, |this, cx| {
                match plan {
                    Ok(plan) if !fits(&plan) => {
                        this.close_menus_and_modals();
                        this.no_space = Some(plan);
                    }
                    // A plan that cannot be read: the command says why.
                    _ => this.dispatch(AppCommand::Download(scope)),
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// A collection's files under its title: how many are here, and
    /// downloading, cancelling or removing them. `name` names it in the
    /// removal's title.
    pub(crate) fn render_collection_files(
        &self,
        id: &'static str,
        scope: DownloadScope,
        name: String,
        files: &CollectionFiles,
        cx: &mut Context<Self>,
    ) -> Option<gpui::AnyElement> {
        let t = theme();
        let state = collection_state(files);
        let row = div()
            .flex()
            .items_center()
            .gap_2()
            .text_size(px(12.))
            .text_color(t.text_muted);
        let download = |label: String, cx: &mut Context<Self>| {
            let scope = scope.clone();
            Self::ghost_text_button(
                (id, 0usize),
                label,
                cx.listener(move |this, _, _, cx| {
                    this.request_download(scope.clone(), cx);
                    cx.notify();
                }),
            )
        };
        let remove = |cx: &mut Context<Self>| {
            let scope = scope.clone();
            let name = name.clone();
            Self::ghost_text_button(
                (id, 1usize),
                "Remove…",
                cx.listener(move |this, _, _, cx| {
                    this.open_removal_modal(scope.clone(), name.clone(), cx);
                    cx.notify();
                }),
            )
        };
        let row = match state {
            CollectionState::Empty => return None,
            CollectionState::Partial {
                local,
                tracks,
                to_download,
                bytes,
            } => row
                .child(format!("{local} of {tracks} on this device"))
                .child(download(
                    format!("Download {to_download} · {}", format_bytes(bytes)),
                    cx,
                ))
                .when(local > 0, |row| row.child(remove(cx))),
            CollectionState::Downloading {
                downloading,
                local,
                tracks,
                fraction,
            } => {
                let scope = scope.clone();
                row.child(progress_ring(12., Some(fraction), t.accent))
                    .child(format!(
                        "Downloading {} · {local} of {tracks} on this device",
                        tracks_text(downloading)
                    ))
                    .child(Self::ghost_text_button(
                        (id, 2usize),
                        "Cancel",
                        cx.listener(move |this, _, _, cx| {
                            this.dispatch(AppCommand::CancelDownloads(scope.clone()));
                            cx.notify();
                        }),
                    ))
            }
            CollectionState::AllHere { bytes } => row
                .child(Self::icon_image_colored(Icon::Check, 12., t.icon_muted))
                .child(format!("On this device · {}", format_bytes(bytes)))
                .child(remove(cx)),
        };
        Some(row.into_any_element())
    }

    /// The downloads' button in the window header, while there are some:
    /// the session's progress, and a dot when some failed.
    pub(crate) fn render_downloads_button(&self, cx: &mut Context<Self>) -> gpui::AnyElement {
        let t = theme();
        let downloads = &self.library_info_view.downloads;
        let done = fraction(
            downloads.done_bytes,
            downloads.done_bytes + downloads.remaining_bytes,
        );
        let mut lines = vec![SharedString::from(format!(
            "{} files left · {}",
            downloads.remaining,
            format_bytes(downloads.remaining_bytes)
        ))];
        if !downloads.failures.is_empty() {
            lines.push(format!("{} failed", downloads.failures.len()).into());
        }
        div()
            .id("header-downloads")
            .flex_none()
            .w(px(22.))
            .h(px(22.))
            .relative()
            .rounded_sm()
            .cursor_pointer()
            .flex()
            .items_center()
            .justify_center()
            .hover(|style| style.bg(theme().ghost_hover))
            .active(|style| style.bg(theme().ghost_selected))
            .child(progress_ring(18., Some(done), t.accent))
            .child(
                div()
                    .absolute()
                    .size_full()
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(Self::icon_image_colored(Icon::ArrowDown, 10., t.icon)),
            )
            .when(!downloads.failures.is_empty(), |this| {
                this.child(
                    div()
                        .absolute()
                        .top(px(1.))
                        .right(px(1.))
                        .w(px(6.))
                        .h(px(6.))
                        .rounded_full()
                        .bg(t.danger_text),
                )
            })
            .tooltip(Tooltip::builder("Downloads".into(), lines))
            .on_click(cx.listener(|this, _, _, cx| {
                cx.stop_propagation();
                this.close_menus_and_modals();
                this.is_downloads_modal_open = true;
                cx.notify();
            }))
            .into_any_element()
    }

    /// Closing the downloads' overview: the failures it showed are seen.
    pub(crate) fn close_downloads_modal(&mut self) {
        if self.is_downloads_modal_open {
            self.is_downloads_modal_open = false;
            self.dispatch(AppCommand::ClearDownloadFailures);
        }
    }

    /// What remains, the files running and those that failed.
    pub(crate) fn render_downloads_modal(&self, cx: &mut Context<Self>) -> gpui::AnyElement {
        if !self.is_downloads_modal_open {
            return div().into_any_element();
        }
        let t = theme();
        let downloads = &self.library_info_view.downloads;
        let summary = if downloads.remaining == 0 {
            "Nothing left to download".to_owned()
        } else {
            format!(
                "{} files left · {}",
                downloads.remaining,
                format_bytes(downloads.remaining_bytes)
            )
        };
        let header = div()
            .w_full()
            .h(px(40.))
            .px(px(10.))
            .flex()
            .items_center()
            .gap_2()
            .child(
                div()
                    .flex_1()
                    .text_size(px(14.))
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .child("Downloads"),
            )
            .when(downloads.remaining > 0, |this| {
                this.child(Self::ghost_text_button(
                    "cancel-all-downloads",
                    "Cancel all",
                    cx.listener(|this, _, _, cx| {
                        this.dispatch(AppCommand::CancelAllDownloads);
                        cx.notify();
                    }),
                ))
            })
            .child(Self::ghost_icon_button(
                "close-downloads",
                Icon::Close,
                cx.listener(|this, _, _, cx| {
                    this.close_downloads_modal();
                    cx.notify();
                }),
            ));

        let running = downloads.running.iter().enumerate().map(|(index, file)| {
            let blob = file.blob.clone();
            div()
                .w_full()
                .py_1()
                .flex()
                .flex_col()
                .gap_1()
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .child(file.title.clone()),
                        )
                        .child(
                            div()
                                .flex_none()
                                .text_size(px(12.))
                                .text_color(t.text_muted)
                                .child(format!(
                                    "{} of {}",
                                    format_bytes(file.received),
                                    format_bytes(file.size)
                                )),
                        )
                        .child(Self::ghost_icon_button(
                            ("cancel-download", index),
                            Icon::Close,
                            cx.listener(move |this, _, _, cx| {
                                this.dispatch(AppCommand::CancelDownloads(DownloadScope::File(
                                    blob.clone(),
                                )));
                                cx.notify();
                            }),
                        )),
                )
                .child(
                    div().w_full().h(px(3.)).rounded_sm().bg(t.divider).child(
                        div()
                            .h_full()
                            .rounded_sm()
                            .bg(t.accent)
                            .w(relative(fraction(file.received, file.size))),
                    ),
                )
        });

        let failures = downloads.failures.iter().enumerate().map(|(index, file)| {
            let blob = file.blob.clone();
            div()
                .w_full()
                .py_1()
                .flex()
                .items_center()
                .gap_2()
                .child(Self::icon_image_colored(Icon::Warning, 14., t.danger_text))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .child(div().truncate().child(file.title.clone()))
                        .child(
                            div()
                                .truncate()
                                .text_size(px(12.))
                                .text_color(t.danger_text)
                                .child(file.reason.clone()),
                        ),
                )
                .child(Self::ghost_text_button(
                    ("retry-download", index),
                    "Retry",
                    cx.listener(move |this, _, _, cx| {
                        this.request_download(DownloadScope::File(blob.clone()), cx);
                        cx.notify();
                    }),
                ))
        });

        let card =
            div()
                .w(px(480.))
                .max_w_full()
                .pb_2()
                .bg(t.bg_surface)
                .border_1()
                .border_color(t.border_modal)
                .rounded_lg()
                .shadow_lg()
                .flex()
                .flex_col()
                .text_size(px(13.))
                .child(header)
                .child(
                    div()
                        .id("downloads-list")
                        .max_h(px(420.))
                        .overflow_y_scroll()
                        .px(px(10.))
                        .flex()
                        .flex_col()
                        .gap_1()
                        .children(downloads.paused.clone().map(|paused| {
                            div().text_size(px(12.)).text_color(t.warning).child(paused)
                        }))
                        .child(
                            div()
                                .text_size(px(12.))
                                .text_color(t.text_muted)
                                .child(summary),
                        )
                        .children(downloads.message.clone().map(|message| {
                            div()
                                .text_size(px(12.))
                                .text_color(t.text_muted)
                                .child(message)
                        }))
                        .children(running)
                        .when(!downloads.failures.is_empty(), |this| {
                            this.child(Self::sidebar_divider())
                                .child(
                                    div()
                                        .font_weight(gpui::FontWeight::SEMIBOLD)
                                        .child("Failed"),
                                )
                                .children(failures)
                        }),
                );

        modal_layer(
            "downloads-modal",
            card,
            Some(Box::new(cx.listener(|this, _, _, cx| {
                this.close_downloads_modal();
                cx.notify();
            }))),
        )
    }

    /// A download refused for the space it needs.
    pub(crate) fn render_no_space_modal(&self, cx: &mut Context<Self>) -> gpui::AnyElement {
        let Some(plan) = self.no_space else {
            return div().into_any_element();
        };
        let t = theme();
        let close = || {
            cx.listener(|this: &mut Self, _: &gpui::ClickEvent, _, cx| {
                this.no_space = None;
                cx.notify();
            })
        };
        let card = div()
            .w(px(380.))
            .px_4()
            .py_4()
            .bg(t.bg_surface)
            .border_1()
            .border_color(t.border_modal)
            .rounded_lg()
            .shadow_lg()
            .flex()
            .flex_col()
            .gap_3()
            .text_size(px(13.))
            .child(
                div()
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .child("Not enough space"),
            )
            .child(div().text_color(t.text_muted).child(format!(
                "{} to download ({}), {} free on this device.",
                format_bytes(plan.bytes),
                tracks_text(plan.tracks),
                format_bytes(plan.free_bytes.unwrap_or_default())
            )))
            .child(div().flex().justify_end().child(Self::ghost_text_button(
                "close-no-space",
                "OK",
                close(),
            )));
        modal_layer("no-space-modal", card, Some(Box::new(close())))
    }
}

/// A small mark on an album: all its files here, or some.
pub(crate) fn collection_badge(files: &CollectionFiles) -> Option<gpui::AnyElement> {
    let t = theme();
    if files.tracks > 0 && files.local >= files.tracks {
        Some(TapeRoot::icon_image_colored(Icon::Check, 14., t.icon_muted))
    } else if files.local > 0 {
        Some(half_disc(11., t.icon_muted).into_any_element())
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn files(tracks: u32, local: u32, downloading: u32) -> CollectionFiles {
        CollectionFiles {
            tracks,
            local,
            downloading,
            bytes: u64::from(tracks) * 10,
            local_bytes: u64::from(local) * 10,
        }
    }

    #[test]
    fn a_header_offers_what_is_missing_then_follows_the_download() {
        assert_eq!(collection_state(&files(0, 0, 0)), CollectionState::Empty);
        assert_eq!(
            collection_state(&files(10, 4, 0)),
            CollectionState::Partial {
                local: 4,
                tracks: 10,
                to_download: 6,
                bytes: 60
            }
        );
        assert_eq!(
            collection_state(&files(10, 5, 3)),
            CollectionState::Downloading {
                downloading: 3,
                local: 5,
                tracks: 10,
                fraction: 0.5
            }
        );
        assert_eq!(
            collection_state(&files(10, 10, 0)),
            CollectionState::AllHere { bytes: 100 }
        );
    }

    #[test]
    fn a_download_that_does_not_fit_is_refused() {
        let plan = |free| DownloadPlan {
            tracks: 2,
            bytes: 100,
            free_bytes: free,
        };
        assert!(fits(&plan(Some(100))));
        assert!(!fits(&plan(Some(99))));
        assert!(fits(&plan(None)));
    }
}
