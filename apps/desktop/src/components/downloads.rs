//! Download controls and selectable progress, failures and disk-space warnings.

use gpui::prelude::*;
use gpui::{Context, SharedString, Window, div, px, relative, rems};
use tape_app::{
    AppCommand, CollectionAvailability, CollectionFiles, CollectionState, DownloadPlan,
    DownloadScope, FileCommand,
};

use crate::components::file_status::fraction;
use crate::components::progress_ring::{half_disc, progress_ring, spinner};
use crate::components::selectable_text::selectable_text;
use crate::components::tooltip::Tooltip;
use crate::components::ui::{
    card, dialog_footer, dialog_header, ghost_icon_button, h_flex, icon, link_button, modal_card,
    modal_layer, mono, muted_text, primary_button, secondary_button, v_flex,
};
use crate::helpers::{format_bytes, format_speed, tracks_text};
use crate::icons::Icon;
use crate::root::{Overlay, TapeRoot};
use crate::theme::theme;

/// Whether a download fits in the free space (unknown: it may).
fn fits(plan: &DownloadPlan) -> bool {
    plan.free_bytes.is_none_or(|free| plan.bytes <= free)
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
        let CollectionFiles {
            local,
            tracks,
            local_bytes,
            ..
        } = *files;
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
        let state = files.download_state();
        let (indicator, count_id, status) = match state {
            CollectionState::Empty => return None,
            CollectionState::Partial { .. } => (
                progress_ring(12., Some(fraction(local.into(), tracks.into())), t.accent)
                    .into_any_element(),
                10usize,
                None,
            ),
            CollectionState::Pending => (
                spinner((id, 3usize), 12., t.accent).into_any_element(),
                13,
                Some("Starting…"),
            ),
            CollectionState::Downloading => (
                progress_ring(12., Some(fraction(local_bytes, files.bytes)), t.accent)
                    .into_any_element(),
                11,
                Some("Downloading"),
            ),
            CollectionState::AllHere => (icon(Icon::Check, 12., t.icon_muted), 12, None),
        };
        let actions = h_flex().ml(px(-6.));
        let actions = match state {
            CollectionState::Empty => unreachable!(),
            CollectionState::Partial {
                missing_tracks,
                missing_bytes,
            } => actions
                .child(download(
                    format!(
                        "Download {missing_tracks} · {}",
                        format_bytes(missing_bytes)
                    ),
                    cx,
                ))
                .when(local > 0, |row| row.child(remove(cx))),
            CollectionState::Pending | CollectionState::Downloading => actions.child(link_button(
                (id, 2usize),
                "Cancel",
                Some(Box::new(cx.listener(move |this, _, _, cx| {
                    this.dispatch(AppCommand::Files(FileCommand::CancelDownloads(
                        scope.clone(),
                    )));
                    cx.notify();
                }))),
            )),
            CollectionState::AllHere => actions.child(remove(cx)),
        };

        Some(
            h_flex()
                .flex_wrap()
                .gap_2()
                .text_xs()
                .text_color(t.text_muted)
                .child(
                    h_flex()
                        .flex_none()
                        .gap_2()
                        .child(indicator)
                        .children(status)
                        .child(
                            mono(div())
                                .text_color(t.text_secondary)
                                .child(selectable_text(
                                    (id, count_id),
                                    format!("{local}/{tracks}"),
                                )),
                        )
                        .when(local_bytes > 0, |row| {
                            row.child(
                                mono(div()).child(selectable_text(
                                    (id, 14usize),
                                    format_bytes(local_bytes),
                                )),
                            )
                        }),
                )
                .child(actions)
                .into_any_element(),
        )
    }

    /// The downloads' button in the window header, while there are some:
    /// the session's progress, and a dot when some failed.
    pub(crate) fn render_downloads_button(&self, cx: &mut Context<Self>) -> gpui::AnyElement {
        let t = theme();
        let downloads = &self.downloads_view;
        let running_received: u64 = downloads.running.iter().map(|file| file.received).sum();
        let transferred = downloads.done_bytes.saturating_add(running_received);
        let total = downloads
            .done_bytes
            .saturating_add(downloads.remaining_bytes);
        let paused = downloads.paused.is_some();
        let starting = !paused && downloads.remaining > 0 && transferred == 0;
        let done = fraction(transferred, total);
        let mut status_line = format!(
            "{} files left · {}",
            downloads.remaining,
            format_bytes(downloads.remaining_bytes)
        );
        if let Some(speed) = downloads.bytes_per_second {
            status_line.push_str(&format!(" · {}", format_speed(speed)));
        }
        let mut lines = vec![SharedString::from(status_line)];
        if !downloads.failures.is_empty() {
            lines.push(format!("{} failed", downloads.failures.len()).into());
        }
        let ring = if starting {
            spinner("header-downloads-spinner", 18., t.accent).into_any_element()
        } else {
            progress_ring(18., Some(done), t.accent).into_any_element()
        };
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
            .child(ring)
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

    /// What remains, global progress + throughput, the files running and those that failed.
    pub(crate) fn render_downloads_modal(&self, cx: &mut Context<Self>) -> gpui::AnyElement {
        let t = theme();
        let downloads = &self.downloads_view;
        let running_received: u64 = downloads.running.iter().map(|file| file.received).sum();
        let total_files = downloads.done + downloads.remaining;
        let total_bytes = downloads
            .done_bytes
            .saturating_add(downloads.remaining_bytes);
        let transferred_bytes = downloads
            .done_bytes
            .saturating_add(running_received)
            .min(total_bytes);
        let paused = downloads.paused.is_some();
        let starting = !paused && downloads.remaining > 0 && transferred_bytes == 0;
        let global_progress = if downloads.remaining == 0 {
            if total_bytes > 0 { 1.0 } else { 0.0 }
        } else {
            fraction(transferred_bytes, total_bytes)
        };
        let summary = if downloads.remaining == 0 {
            "Nothing left to download".to_owned()
        } else if paused {
            format!("Paused · {} files left", downloads.remaining)
        } else if starting {
            format!("Starting · {} files", total_files)
        } else {
            format!("{} of {} files", downloads.done, total_files)
        };
        let speed_text = if paused {
            String::new()
        } else if let Some(speed) = downloads.bytes_per_second {
            format_speed(speed)
        } else if starting {
            "Starting…".to_owned()
        } else {
            String::new()
        };
        let header = dialog_header(
            "Downloads",
            None::<&str>,
            Some(Box::new(cx.listener(|this, _, window, cx| {
                this.close_overlay(window, cx)
            }))),
        )
        .h(px(40.))
        .px(px(10.));
        let cancel_all = (downloads.remaining > 0).then(|| {
            secondary_button(
                "cancel-all-downloads",
                "Cancel all",
                Some(Box::new(cx.listener(|this, _, _, cx| {
                    this.dispatch(AppCommand::Files(FileCommand::CancelAllDownloads));
                    cx.notify();
                }))),
            )
        });

        let global_icon = if paused {
            icon(Icon::Warning, 14., t.warning)
        } else if starting {
            spinner("downloads-global-spinner", 14., t.accent).into_any_element()
        } else if downloads.remaining > 0 {
            progress_ring(14., Some(global_progress), t.accent).into_any_element()
        } else if !downloads.failures.is_empty() {
            icon(Icon::Warning, 14., t.danger_text)
        } else {
            icon(Icon::Check, 14., t.icon_muted)
        };

        let global_section = v_flex()
            .flex_none()
            .px(px(10.))
            .pb(px(10.))
            .gap(px(6.))
            .border_b_1()
            .border_color(t.divider)
            .child(
                h_flex()
                    .gap_2()
                    .child(global_icon)
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_color(t.text_primary)
                            .child(selectable_text("downloads-summary", summary)),
                    )
                    .when(!speed_text.is_empty(), |row| {
                        row.child(
                            mono(div())
                                .flex_none()
                                .text_xs()
                                .text_color(t.text_secondary)
                                .child(selectable_text("downloads-speed", speed_text)),
                        )
                    }),
            )
            .child(
                div().w_full().h(px(4.)).rounded_sm().bg(t.divider).child(
                    div()
                        .h_full()
                        .rounded_sm()
                        .bg(t.accent)
                        .w(relative(global_progress)),
                ),
            )
            .child(
                h_flex()
                    .justify_between()
                    .gap_2()
                    .text_xs()
                    .text_color(t.text_muted)
                    .child(mono(div()).child(selectable_text(
                        "downloads-bytes",
                        if total_bytes > 0 {
                            format!(
                                "{} of {}",
                                format_bytes(transferred_bytes),
                                format_bytes(total_bytes)
                            )
                        } else {
                            "—".to_owned()
                        },
                    )))
                    .when(downloads.remaining > 0, |row| {
                        row.child(mono(div()).child(selectable_text(
                            "downloads-remaining",
                            format!("{} left", downloads.remaining),
                        )))
                    }),
            )
            .children(downloads.paused.clone().map(|paused| {
                div()
                    .text_xs()
                    .text_color(t.warning)
                    .child(selectable_text("downloads-paused", paused))
            }))
            .children(
                (downloads.message.clone()).map(|message| muted_text("downloads-message", message)),
            );

        let queued_count = downloads.remaining.saturating_sub(downloads.running.len());
        let running = downloads.running.iter().enumerate().map(|(index, file)| {
            let blob = file.blob;
            v_flex()
                .w_full()
                .py(px(4.))
                .gap_1()
                .child(
                    h_flex()
                        .gap_2()
                        .child(div().flex_1().min_w_0().truncate().child(selectable_text(
                            ("download-title", index),
                            file.title.clone(),
                        )))
                        .child(
                            mono(div())
                                .flex_none()
                                .text_xs()
                                .text_color(t.text_muted)
                                .child(selectable_text(
                                    ("download-progress", index),
                                    format!(
                                        "{} of {}",
                                        format_bytes(file.received),
                                        format_bytes(file.size)
                                    ),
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
                .py(px(4.))
                .gap_2()
                .child(icon(Icon::Warning, 14., t.danger_text))
                .child(
                    v_flex()
                        .flex_1()
                        .min_w_0()
                        .child(div().truncate().child(selectable_text(
                            ("download-failed-title", index),
                            file.title.clone(),
                        )))
                        .child(div().truncate().text_xs().text_color(t.danger_text).child(
                            selectable_text(("download-failed-reason", index), file.reason.clone()),
                        )),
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

        let card = modal_card(480.)
            .h(px(460.))
            .pb(px(8.))
            .text_size(rems(13. / 16.))
            .child(header)
            .child(global_section)
            .child(
                v_flex()
                    .id("downloads-list")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .px(px(10.))
                    .py(px(6.))
                    .gap_1()
                    .when(
                        !paused && downloads.remaining > 0 && downloads.running.is_empty(),
                        |this| {
                            this.child(
                                h_flex()
                                    .py(px(8.))
                                    .gap_2()
                                    .text_xs()
                                    .text_color(t.text_muted)
                                    .child(spinner("downloads-waiting-spinner", 12., t.accent))
                                    .child(selectable_text(
                                        "downloads-waiting",
                                        "Waiting for transfer to start…",
                                    )),
                            )
                        },
                    )
                    .children(running)
                    .when(
                        !paused && !downloads.running.is_empty() && queued_count > 0,
                        |this| {
                            this.child(
                                muted_text(
                                    "downloads-queued",
                                    format!("{queued_count} more queued"),
                                )
                                .py(px(4.)),
                            )
                        },
                    )
                    .when(!downloads.failures.is_empty(), |this| {
                        this.when(!downloads.running.is_empty(), |this| {
                            this.child(Self::sidebar_divider())
                        })
                        .child(
                            div()
                                .font_weight(gpui::FontWeight::SEMIBOLD)
                                .child("Failed"),
                        )
                        .children(failures)
                    }),
            )
            .children(cancel_all.map(|button| {
                dialog_footer(None, [button])
                    .px(px(10.))
                    .pt(px(8.))
                    .border_t_1()
                    .border_color(t.divider)
            }));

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
        let card = card(380.)
            .child(dialog_header("Not enough space", None::<&str>, None))
            .child(
                div()
                    .id("no-space-body")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .text_color(t.text_muted)
                    .child(selectable_text(
                        "no-space-text",
                        format!(
                            "{} to download ({}), {} free on this device.",
                            format_bytes(plan.bytes),
                            tracks_text(plan.tracks as usize),
                            format_bytes(plan.free_bytes.unwrap_or_default())
                        ),
                    )),
            )
            .child(dialog_footer(
                None,
                [primary_button(
                    "close-no-space",
                    "OK",
                    Some(Box::new(close())),
                )],
            ));
        modal_layer("no-space-modal", card, Some(Box::new(close())))
    }
}

/// A small mark on an album: all its files here, or some.
pub(crate) fn collection_badge(files: &CollectionFiles) -> Option<gpui::AnyElement> {
    let t = theme();
    if files.all_here() {
        Some(icon(Icon::Check, 14., t.icon_muted))
    } else if files.local > 0 {
        Some(half_disc(11., t.icon_muted).into_any_element())
    } else {
        None
    }
}

#[cfg(test)]
mod tests;
