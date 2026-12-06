//! Download controls and selectable progress, failures and disk-space warnings.

use gpui::prelude::*;
use gpui::{Context, SharedString, Window, div, px, relative, rems};
use tape_app::{
    AppCommand, CollectionAvailability, CollectionFiles, CollectionState, DownloadPlan,
    DownloadScope, DownloadsViewModel, FileCommand,
};

use crate::components::file_status::fraction;
use crate::components::progress_ring::{half_disc, progress_ring, spinner};
use crate::components::selectable_text::selectable_text;
use crate::components::tooltip::Tooltip;
use crate::components::ui::{
    anchored_menu, card, dialog_footer, dialog_header, h_flex, icon, link_button, modal_layer,
    mono, muted_text, primary_button, v_flex,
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
        let (indicator, status) = match state {
            CollectionState::Empty => return None,
            CollectionState::Partial { .. } => (
                progress_ring(12., Some(fraction(local.into(), tracks.into())), t.accent)
                    .into_any_element(),
                None,
            ),
            CollectionState::Pending => (
                spinner((id, 3usize), 12., t.accent).into_any_element(),
                Some("Starting…"),
            ),
            CollectionState::Downloading => (
                progress_ring(12., Some(fraction(local_bytes, files.bytes)), t.accent)
                    .into_any_element(),
                Some("Downloading"),
            ),
            CollectionState::AllHere => (icon(Icon::Check, 12., t.icon_muted), None),
        };
        let actions = h_flex().flex_wrap().ml(px(-6.));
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
                                .child(selectable_text((id, 10usize), format!("{local}/{tracks}"))),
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
    /// the tracks' progress in the accent (amber while paused), or the
    /// covers' in a neutral tone when only covers download, and a dot when
    /// some failed.
    pub(crate) fn render_downloads_button(&self, cx: &mut Context<Self>) -> gpui::AnyElement {
        let t = theme();
        let summary = Summary::of(&self.downloads_view);
        let downloads = &self.downloads_view;
        let ring = match summary.button {
            ButtonRing::Starting => {
                spinner("header-downloads-spinner", 18., t.accent).into_any_element()
            }
            ButtonRing::Tracks => {
                let color = if summary.paused { t.warning } else { t.accent };
                progress_ring(18., Some(summary.tracks_progress), color).into_any_element()
            }
            ButtonRing::Covers => {
                progress_ring(18., Some(summary.covers_progress), t.icon_muted).into_any_element()
            }
            ButtonRing::Idle => progress_ring(18., Some(1.0), t.icon_muted).into_any_element(),
        };
        let mut lines: Vec<SharedString> = Vec::new();
        if downloads.remaining > 0 {
            let mut line = format!(
                "{} left · {}",
                tracks_text(downloads.remaining),
                format_bytes(downloads.remaining_bytes)
            );
            if let Some(speed) = downloads.bytes_per_second {
                line.push_str(&format!(" · {}", format_speed(speed)));
            }
            lines.push(line.into());
        }
        if downloads.covers_remaining > 0 {
            lines.push(covers_text(downloads.covers_remaining, "left").into());
        }
        if !downloads.failures.is_empty() {
            lines.push(format!("{} failed", tracks_text(downloads.failures.len())).into());
        }
        let open = matches!(self.overlays.last(), Some(Overlay::Downloads(_)));
        h_flex()
            .id("header-downloads")
            .flex_none()
            .w(px(22.))
            .h(px(22.))
            .relative()
            .rounded_sm()
            .cursor_pointer()
            .justify_center()
            .when(open, |this| this.bg(t.ghost_selected))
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
            .on_click(cx.listener(|this, event: &gpui::ClickEvent, window, cx| {
                cx.stop_propagation();
                if matches!(this.overlays.last(), Some(Overlay::Downloads(_))) {
                    this.close_overlay(window, cx);
                    return;
                }
                // Centered under the button, below the header; the menu
                // snaps inside the window near its edges.
                let position = gpui::point(
                    event.position().x - px(POPOVER_WIDTH / 2.),
                    theme().title_bar_height + px(4.),
                );
                this.open_overlay(Overlay::Downloads(position), window, cx);
            }))
            .into_any_element()
    }

    /// A small menu under the header's button: a bar for the tracks and one
    /// for the covers, each while some remain, failures in one line, and
    /// cancelling it all. Each track's row shows its own file.
    pub(crate) fn render_downloads_popover(
        &self,
        position: gpui::Point<gpui::Pixels>,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        let t = theme();
        let downloads = &self.downloads_view;
        let summary = Summary::of(downloads);

        let status = if summary.paused {
            Some(
                div()
                    .text_color(t.warning)
                    .child("Paused")
                    .into_any_element(),
            )
        } else if let Some(speed) = downloads.bytes_per_second {
            Some(
                mono(div())
                    .text_color(t.text_secondary)
                    .child(selectable_text("downloads-speed", format_speed(speed)))
                    .into_any_element(),
            )
        } else if summary.starting {
            Some(
                h_flex()
                    .gap_1()
                    .text_color(t.text_muted)
                    .child(spinner("downloads-starting-spinner", 10., t.accent))
                    .child("Starting")
                    .into_any_element(),
            )
        } else {
            None
        };
        let header = h_flex()
            .justify_between()
            .gap_2()
            .child(
                div()
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .text_color(t.text_primary)
                    .child("Downloads"),
            )
            .children(status.map(|status| div().text_xs().child(status)));

        let bar = |height: f32, share: f32, color: gpui::Rgba| {
            div()
                .w_full()
                .h(px(height))
                .rounded_sm()
                .bg(t.divider)
                .child(div().h_full().rounded_sm().bg(color).w(relative(share)))
        };
        let count_line =
            |label: &'static str, label_color: gpui::Rgba, done: usize, total: usize| {
                h_flex()
                    .justify_between()
                    .gap_2()
                    .child(div().text_color(label_color).child(label))
                    .child(
                        mono(h_flex())
                            .gap_1()
                            .text_xs()
                            .child(div().text_color(t.text_primary).child(done.to_string()))
                            .child(div().text_color(t.text_faint).child(format!("of {total}"))),
                    )
            };

        let tracks = (downloads.remaining > 0).then(|| {
            let left = if summary.paused || downloads.bytes_per_second.is_none() {
                format!("{} left", downloads.remaining)
            } else {
                downloads
                    .bytes_per_second
                    .map(|speed| time_left(summary.bytes_left, speed))
                    .unwrap_or_default()
            };
            v_flex()
                .gap(px(5.))
                .child(count_line(
                    "Tracks",
                    t.text_primary,
                    downloads.done,
                    downloads.done + downloads.remaining,
                ))
                .child(bar(
                    4.,
                    summary.tracks_progress,
                    if summary.paused { t.warning } else { t.accent },
                ))
                .child(
                    mono(h_flex())
                        .justify_between()
                        .gap_2()
                        .text_xs()
                        .text_color(t.text_faint)
                        .child(selectable_text(
                            "downloads-bytes",
                            format!(
                                "{} of {}",
                                format_bytes(summary.transferred_bytes),
                                format_bytes(summary.total_bytes)
                            ),
                        ))
                        .child(selectable_text("downloads-left", left)),
                )
        });

        let covers = (downloads.covers_remaining > 0).then(|| {
            v_flex()
                .gap(px(5.))
                .child(count_line(
                    "Covers",
                    t.text_muted,
                    downloads.covers_done,
                    downloads.covers_done + downloads.covers_remaining,
                ))
                .child(bar(3., summary.covers_progress, t.text_faint))
        });

        let paused =
            (downloads.paused.clone()).map(|reason| warning_notice("downloads-paused", reason));
        let warning =
            (downloads.warning.clone()).map(|text| warning_notice("downloads-warning", text));

        let failures = (!downloads.failures.is_empty()).then(|| {
            let blobs: Vec<_> = downloads.failures.iter().map(|file| file.blob).collect();
            let latest = downloads
                .failures
                .last()
                .map(|file| file.reason.clone())
                .unwrap_or_default();
            v_flex()
                .gap(px(2.))
                .child(
                    h_flex()
                        .gap_2()
                        .child(icon(Icon::CircleAlert, 13., t.danger_text))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .text_color(t.danger_text)
                                .child(format!("{} failed", tracks_text(blobs.len()))),
                        )
                        .child(
                            h_flex()
                                .mr(px(-6.))
                                .child(link_button(
                                    "downloads-retry",
                                    "Retry",
                                    Some(Box::new(cx.listener(move |this, _, window, cx| {
                                        this.request_download(
                                            DownloadScope::Files(blobs.clone()),
                                            window,
                                            cx,
                                        );
                                        cx.notify();
                                    }))),
                                ))
                                .child(link_button(
                                    "downloads-dismiss",
                                    "Dismiss",
                                    Some(Box::new(cx.listener(|this, _, _, cx| {
                                        this.dispatch(AppCommand::Files(
                                            FileCommand::ClearDownloadFailures,
                                        ));
                                        cx.notify();
                                    }))),
                                )),
                        ),
                )
                .child(
                    div()
                        .pl(px(21.))
                        .text_xs()
                        .text_color(t.text_muted)
                        .line_clamp(2)
                        .child(selectable_text("downloads-failure-reason", latest)),
                )
        });

        let nothing = (downloads.remaining == 0
            && downloads.covers_remaining == 0
            && downloads.failures.is_empty())
        .then(|| {
            h_flex()
                .gap_2()
                .text_color(t.text_muted)
                .child(icon(Icon::Check, 12., t.icon_muted))
                .child("Nothing left to download")
        });

        let any_left = downloads.remaining > 0 || downloads.covers_remaining > 0;
        let footer = any_left.then(|| {
            h_flex()
                .justify_end()
                .pt(px(6.))
                .mr(px(-6.))
                .border_t_1()
                .border_color(t.divider)
                .child(link_button(
                    "cancel-all-downloads",
                    "Cancel all",
                    Some(Box::new(cx.listener(|this, _, _, cx| {
                        this.dispatch(AppCommand::Files(FileCommand::CancelAllDownloads));
                        cx.notify();
                    }))),
                ))
        });

        let card = v_flex()
            .id("downloads-popover")
            .w(px(POPOVER_WIDTH))
            .px(px(12.))
            .pt(px(10.))
            .pb(px(if footer.is_some() { 4. } else { 10. }))
            .gap(px(12.))
            .bg(t.bg_surface)
            .border_1()
            .border_color(t.border_modal)
            .rounded_lg()
            .shadow_lg()
            .text_size(rems(13. / 16.))
            .text_color(t.text_primary)
            .child(header)
            .children(nothing)
            .children(tracks)
            .children(paused)
            .children(covers)
            .children(failures)
            .children(warning)
            .children(
                downloads
                    .message
                    .clone()
                    .map(|message| muted_text("downloads-message", message)),
            )
            .children(footer);
        anchored_menu(
            position,
            card,
            cx.listener(|this, _: &gpui::MouseDownEvent, window, cx| {
                this.close_overlay(window, cx)
            }),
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

const POPOVER_WIDTH: f32 = 280.;

/// What the header's button draws.
#[derive(Debug, Clone, Copy, PartialEq)]
enum ButtonRing {
    /// Tracks asked for, no byte yet.
    Starting,
    Tracks,
    /// Only covers download.
    Covers,
    /// Nothing left: failures only.
    Idle,
}

/// The numbers the button and the popover share.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Summary {
    paused: bool,
    starting: bool,
    transferred_bytes: u64,
    total_bytes: u64,
    bytes_left: u64,
    tracks_progress: f32,
    covers_progress: f32,
    button: ButtonRing,
}

impl Summary {
    fn of(downloads: &DownloadsViewModel) -> Self {
        let running: u64 = downloads.running.iter().map(|file| file.received).sum();
        let total_bytes = downloads
            .done_bytes
            .saturating_add(downloads.remaining_bytes);
        let transferred_bytes = downloads
            .done_bytes
            .saturating_add(running)
            .min(total_bytes);
        let paused = downloads.paused.is_some();
        let starting = !paused && downloads.remaining > 0 && transferred_bytes == 0;
        let covers_total = downloads.covers_done + downloads.covers_remaining;
        let button = if downloads.remaining > 0 {
            if starting {
                ButtonRing::Starting
            } else {
                ButtonRing::Tracks
            }
        } else if downloads.covers_remaining > 0 {
            ButtonRing::Covers
        } else {
            ButtonRing::Idle
        };
        Self {
            paused,
            starting,
            transferred_bytes,
            total_bytes,
            bytes_left: total_bytes - transferred_bytes,
            tracks_progress: fraction(transferred_bytes, total_bytes),
            covers_progress: fraction(downloads.covers_done as u64, covers_total as u64),
            button,
        }
    }
}

/// "3 covers left", "1 cover done".
/// A caveat in the popover, in the warning colors: why nothing downloads
/// any more, or what "Cancel all" leaves.
fn warning_notice(id: &'static str, text: String) -> impl IntoElement {
    let t = theme();
    h_flex()
        .items_start()
        .gap_2()
        .px(px(8.))
        .py(px(6.))
        .rounded(px(4.))
        .bg(t.warning_bg)
        .text_xs()
        .text_color(t.warning)
        .child(div().pt(px(1.)).child(icon(Icon::Warning, 12., t.warning)))
        .child(div().flex_1().min_w_0().child(selectable_text(id, text)))
}

fn covers_text(count: usize, what: &str) -> String {
    let noun = if count == 1 { "cover" } else { "covers" };
    format!("{count} {noun} {what}")
}

/// Roughly how long `bytes` take at `bytes_per_second`: "<1 min", "~4 min",
/// "~1 h 20 min".
fn time_left(bytes: u64, bytes_per_second: u64) -> String {
    let seconds = bytes / bytes_per_second.max(1);
    let minutes = seconds.div_ceil(60);
    if seconds < 60 {
        "<1 min".to_owned()
    } else if minutes < 60 {
        format!("~{minutes} min")
    } else if minutes.is_multiple_of(60) {
        format!("~{} h", minutes / 60)
    } else {
        format!("~{} h {} min", minutes / 60, minutes % 60)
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
