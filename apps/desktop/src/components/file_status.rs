use gpui::prelude::*;
use gpui::{Context, SharedString, div, px};
use tape_app::{
    AppCommand, DeviceViewModel, DownloadScope, FileCommand, FileStatus as TrackFile, RunningFile,
    TrackRowViewModel,
};

use crate::components::progress_ring::{progress_ring, spinner};
use crate::components::tooltip::Tooltip;
use crate::components::ui::{h_flex, icon};
use crate::helpers::format_bytes;
use crate::icons::Icon;
use crate::root::TapeRoot;
use crate::theme::theme;

/// Where a track's audio file is, and what a click on its icon does.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum FileStatus {
    /// On this device, playable. A click asks to remove it.
    Local,
    /// Not here; these devices can provide it now. A click downloads it.
    Downloadable { from: Vec<String> },
    /// Requested and queued, waiting for the transfer to start. A click cancels.
    Pending,
    /// Handed to the downloader: waiting for bytes, or running with bytes
    /// received of its size. A click cancels.
    Downloading { bytes: Option<(u64, u64)> },
    /// Its download failed in this session. A click retries.
    Failed { reason: String },
    /// It was here and is gone. A click downloads it again.
    Missing { holders: Vec<String> },
    /// Not here, and no device can provide it now. No action.
    Unavailable { holders: Vec<String> },
}

pub(crate) fn file_status(
    track: &TrackRowViewModel,
    devices: &[DeviceViewModel],
    running: &[RunningFile],
) -> FileStatus {
    let names = || track.reported_on.iter().map(|h| h.name.clone()).collect();
    match &track.file {
        TrackFile::Local(_) => FileStatus::Local,
        TrackFile::Pending => FileStatus::Pending,
        TrackFile::Missing => FileStatus::Missing { holders: names() },
        TrackFile::Failed(reason) => FileStatus::Failed {
            reason: reason.clone(),
        },
        TrackFile::Downloading => FileStatus::Downloading {
            bytes: (running.iter())
                .find(|file| Some(&file.blob) == track.blob.as_ref())
                .filter(|file| file.received > 0)
                .map(|file| (file.received, file.size)),
        },
        TrackFile::Remote => {
            let from: Vec<String> = (track.reported_on.iter())
                .filter(|holder| {
                    (devices.iter()).any(|device| {
                        device.id == holder.device_id && device.sync.can_provide_files()
                    })
                })
                .map(|holder| holder.name.clone())
                .collect();
            if from.is_empty() {
                FileStatus::Unavailable { holders: names() }
            } else {
                FileStatus::Downloadable { from }
            }
        }
    }
}

/// The share of a download done, 0 to 1.
pub(crate) fn fraction(done: u64, total: u64) -> f32 {
    if total == 0 {
        0.0
    } else {
        (done as f64 / total as f64).clamp(0.0, 1.0) as f32
    }
}

/// The tooltip's first line and the lines under it.
fn tooltip_text(status: &FileStatus) -> (&'static str, Vec<String>) {
    match status {
        FileStatus::Local => (
            "On this device",
            vec!["Click to remove from this device".to_owned()],
        ),
        FileStatus::Downloadable { from } => {
            let mut lines = from.clone();
            lines.push("Click to download".to_owned());
            ("Available from", lines)
        }
        FileStatus::Pending => ("Starting download", vec!["Click to cancel".to_owned()]),
        FileStatus::Downloading { bytes: None } => {
            ("Waiting to download", vec!["Click to cancel".to_owned()])
        }
        FileStatus::Downloading {
            bytes: Some((received, size)),
        } => (
            "Downloading",
            vec![
                format!("{} of {}", format_bytes(*received), format_bytes(*size)),
                "Click to cancel".to_owned(),
            ],
        ),
        FileStatus::Failed { reason } => (
            "Download failed",
            vec![reason.clone(), "Click to retry".to_owned()],
        ),
        FileStatus::Missing { holders } => {
            let mut lines = Vec::new();
            if !holders.is_empty() {
                lines.push("Also on".to_owned());
                lines.extend(holders.iter().cloned());
            }
            lines.push("Click to download it again".to_owned());
            ("This file is gone from this device", lines)
        }
        FileStatus::Unavailable { holders } if holders.is_empty() => {
            ("No device has reported this file", Vec::new())
        }
        FileStatus::Unavailable { holders } => {
            ("On devices that cannot be reached now", holders.clone())
        }
    }
}

impl TapeRoot {
    /// The status icon at the far left of a track row; see [`FileStatus`]
    /// for what a click does. A click does not reach the row. The progress
    /// follows the downloads' view, not the rows.
    pub(crate) fn file_status_icon(
        &self,
        id: impl Into<gpui::ElementId>,
        track: &TrackRowViewModel,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        let t = theme();
        let status = file_status(
            track,
            &self.library_info_view.devices,
            &self.downloads_view.running,
        );
        let id = id.into();
        let (title, lines) = tooltip_text(&status);
        let lines: Vec<SharedString> = lines.into_iter().map(SharedString::from).collect();
        let icon = match &status {
            FileStatus::Local => icon(Icon::Check, 14., t.icon_muted),
            FileStatus::Downloadable { .. } => icon(Icon::CloudDownload, 14., t.text_primary),
            FileStatus::Pending | FileStatus::Downloading { .. } => {
                let indicator = match &status {
                    FileStatus::Downloading {
                        bytes: Some((received, size)),
                    } => progress_ring(13., Some(fraction(*received, *size)), t.accent)
                        .into_any_element(),
                    _ => spinner((id.clone(), "spinner"), 13., t.accent).into_any_element(),
                };
                // The ring or spinner gives way to a cross on hover.
                let group = SharedString::from(format!("{id:?}"));
                h_flex()
                    .size_full()
                    .relative()
                    .justify_center()
                    .group(group.clone())
                    .child(
                        div()
                            .group_hover(group.clone(), |style| style.opacity(0.))
                            .child(indicator),
                    )
                    .child(
                        h_flex()
                            .absolute()
                            .size_full()
                            .justify_center()
                            .opacity(0.)
                            .group_hover(group, |style| style.opacity(1.))
                            .child(icon(Icon::Close, 14., t.text_primary)),
                    )
                    .into_any_element()
            }
            FileStatus::Failed { .. } => icon(Icon::Warning, 14., t.danger_text),
            FileStatus::Missing { .. } => icon(Icon::CircleAlert, 14., t.warning),
            FileStatus::Unavailable { .. } => icon(Icon::Disconnected, 14., t.icon_disabled),
        };
        let track_id = track.id.clone();
        let track_title = track.title.clone();
        let acts = !matches!(status, FileStatus::Unavailable { .. });
        h_flex()
            .id(id)
            .w(px(20.))
            .h(px(20.))
            .flex_none()
            .rounded_sm()
            .justify_center()
            .when(acts, |this| {
                this.cursor_pointer()
                    .hover(|style| style.bg(theme().ghost_hover))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        cx.stop_propagation();
                        let scope = DownloadScope::Track(track_id.clone());
                        match &status {
                            FileStatus::Local => {
                                this.open_removal_modal(scope, track_title.clone(), window, cx)
                            }
                            FileStatus::Pending | FileStatus::Downloading { .. } => {
                                this.dispatch(AppCommand::Files(FileCommand::CancelDownloads(
                                    scope,
                                )));
                            }
                            FileStatus::Downloadable { .. }
                            | FileStatus::Failed { .. }
                            | FileStatus::Missing { .. } => {
                                this.request_download(scope, window, cx)
                            }
                            FileStatus::Unavailable { .. } => {}
                        }
                        cx.notify();
                    }))
            })
            .child(icon)
            .tooltip(Tooltip::builder(SharedString::new_static(title), lines))
            .into_any_element()
    }
}

#[cfg(test)]
mod tests;
