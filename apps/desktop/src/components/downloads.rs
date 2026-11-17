use gpui::prelude::*;
use gpui::{Context, SharedString, Window, div, px, relative};
use tape_app::{AppCommand, CollectionFiles, DownloadPlan, DownloadScope, FileCommand};

use crate::components::file_status::fraction;
use crate::components::progress_ring::{half_disc, progress_ring};
use crate::components::tooltip::Tooltip;
use crate::components::ui::{
    ghost_icon_button, h_flex, icon, link_button, modal_card, modal_layer, v_flex,
};
use crate::helpers::{format_bytes, tracks_text};
use crate::icons::Icon;
use crate::root::{Overlay, TapeRoot};
use crate::theme::theme;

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
    pub(crate) fn request_download(
        &mut self,
        scope: DownloadScope,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let app = self.app_shell.clone();
        cx.spawn_in(window, async move |this, cx| {
            let plan = app.plan_download(scope.clone()).await;
            let _ = this.update_in(cx, |this, window, cx| {
                match plan {
                    Ok(plan) if !fits(&plan) => {
                        this.open_overlay(Overlay::NoSpace(plan), window, cx);
                    }
                    // A plan that cannot be read: the command says why.
                    _ => {
                        this.dispatch(AppCommand::Files(FileCommand::Download(scope)));
                    }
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
        let row = h_flex().gap_2().text_size(px(12.)).text_color(t.text_muted);
        let download = |label: String, cx: &mut Context<Self>| {
            let scope = scope.clone();
            link_button(
                (id, 0usize),
                label,
                Some(Box::new(cx.listener(move |this, _, window, cx| {
                    this.request_download(scope.clone(), window, cx);
                    cx.notify();
                }))),
            )
        };
        let remove = |cx: &mut Context<Self>| {
            let scope = scope.clone();
            let name = name.clone();
            link_button(
                (id, 1usize),
                "Remove…",
                Some(Box::new(cx.listener(move |this, _, window, cx| {
                    this.open_removal_modal(scope.clone(), name.clone(), window, cx);
                }))),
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
                        tracks_text(downloading as usize)
                    ))
                    .child(link_button(
                        (id, 2usize),
                        "Cancel",
                        Some(Box::new(cx.listener(move |this, _, _, cx| {
                            this.dispatch(AppCommand::Files(FileCommand::CancelDownloads(
                                scope.clone(),
                            )));
                            cx.notify();
                        }))),
                    ))
            }
            CollectionState::AllHere { bytes } => row
                .child(icon(Icon::Check, 12., t.icon_muted))
                .child(format!("On this device · {}", format_bytes(bytes)))
                .child(remove(cx)),
        };
        Some(row.into_any_element())
    }

    /// The downloads' button in the window header, while there are some:
    /// the session's progress, and a dot when some failed.
    pub(crate) fn render_downloads_button(&self, cx: &mut Context<Self>) -> gpui::AnyElement {
        let t = theme();
        let downloads = &self.downloads_view;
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
        h_flex()
            .id("header-downloads")
            .flex_none()
            .w(px(22.))
            .h(px(22.))
            .relative()
            .rounded_sm()
            .cursor_pointer()
            .justify_center()
            .hover(|style| style.bg(theme().ghost_hover))
            .active(|style| style.bg(theme().ghost_selected))
            .child(progress_ring(18., Some(done), t.accent))
            .child(h_flex().absolute().size_full().justify_center().child(icon(
                Icon::ArrowDown,
                10.,
                t.icon,
            )))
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
            .on_click(cx.listener(|this, _, window, cx| {
                cx.stop_propagation();
                this.open_overlay(Overlay::Downloads, window, cx);
            }))
            .into_any_element()
    }

    /// What remains, the files running and those that failed.
    pub(crate) fn render_downloads_modal(&self, cx: &mut Context<Self>) -> gpui::AnyElement {
        let t = theme();
        let downloads = &self.downloads_view;
        let summary = if downloads.remaining == 0 {
            "Nothing left to download".to_owned()
        } else {
            format!(
                "{} files left · {}",
                downloads.remaining,
                format_bytes(downloads.remaining_bytes)
            )
        };
        let header = h_flex()
            .w_full()
            .h(px(40.))
            .px(px(10.))
            .gap_2()
            .child(
                div()
                    .flex_1()
                    .text_size(px(14.))
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .child("Downloads"),
            )
            .when(downloads.remaining > 0, |this| {
                this.child(link_button(
                    "cancel-all-downloads",
                    "Cancel all",
                    Some(Box::new(cx.listener(|this, _, _, cx| {
                        this.dispatch(AppCommand::Files(FileCommand::CancelAllDownloads));
                        cx.notify();
                    }))),
                ))
            })
            .child(ghost_icon_button(
                "close-downloads",
                Icon::Close,
                cx.listener(|this, _, window, cx| this.close_overlay(window, cx)),
            ));

        let running = downloads.running.iter().enumerate().map(|(index, file)| {
            let blob = file.blob;
            v_flex()
                .w_full()
                .py_1()
                .gap_1()
                .child(
                    h_flex()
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
                        .child(ghost_icon_button(
                            ("cancel-download", index),
                            Icon::Close,
                            cx.listener(move |this, _, _, cx| {
                                this.dispatch(AppCommand::Files(FileCommand::CancelDownloads(
                                    DownloadScope::File(blob),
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
            let blob = file.blob;
            h_flex()
                .w_full()
                .py_1()
                .gap_2()
                .child(icon(Icon::Warning, 14., t.danger_text))
                .child(
                    v_flex()
                        .flex_1()
                        .min_w_0()
                        .child(div().truncate().child(file.title.clone()))
                        .child(
                            div()
                                .truncate()
                                .text_size(px(12.))
                                .text_color(t.danger_text)
                                .child(file.reason.clone()),
                        ),
                )
                .child(link_button(
                    ("retry-download", index),
                    "Retry",
                    Some(Box::new(cx.listener(move |this, _, window, cx| {
                        this.request_download(DownloadScope::File(blob), window, cx);
                        cx.notify();
                    }))),
                ))
        });

        let card =
            modal_card(480.)
                .max_w_full()
                .pb_2()
                .text_size(px(13.))
                .child(header)
                .child(
                    v_flex()
                        .id("downloads-list")
                        .max_h(px(420.))
                        .overflow_y_scroll()
                        .px(px(10.))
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
            Some(Box::new(cx.listener(|this, _, window, cx| {
                this.close_overlay(window, cx)
            }))),
        )
    }

    /// A download refused for the space it needs.
    pub(crate) fn render_no_space_modal(
        &self,
        plan: DownloadPlan,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        let t = theme();
        let close = || {
            cx.listener(|this: &mut Self, _: &gpui::ClickEvent, window, cx| {
                this.close_overlay(window, cx)
            })
        };
        let card = modal_card(380.)
            .px_4()
            .py_4()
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
                tracks_text(plan.tracks as usize),
                format_bytes(plan.free_bytes.unwrap_or_default())
            )))
            .child(div().flex().justify_end().child(link_button(
                "close-no-space",
                "OK",
                Some(Box::new(close())),
            )));
        modal_layer("no-space-modal", card, Some(Box::new(close())))
    }
}

/// A small mark on an album: all its files here, or some.
pub(crate) fn collection_badge(files: &CollectionFiles) -> Option<gpui::AnyElement> {
    let t = theme();
    if files.tracks > 0 && files.local >= files.tracks {
        Some(icon(Icon::Check, 14., t.icon_muted))
    } else if files.local > 0 {
        Some(half_disc(11., t.icon_muted).into_any_element())
    } else {
        None
    }
}

#[cfg(test)]
mod tests;
