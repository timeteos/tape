use gpui::prelude::*;
use gpui::{AnyElement, AnyView, App, Context, ElementId, SharedString, Window, div, px};
use tape_app::{
    AppCommand, DeviceViewModel, DownloadScope, DownloadsViewModel, FileCommand,
    FileStatus as TrackFile, TrackRowViewModel,
};

use crate::components::progress::{completion, fraction, progress_ring, spinner};
use crate::components::tooltip::Tooltip;
use crate::components::ui::{h_flex, icon};
use crate::helpers::format_bytes;
use crate::icons::Icon;
use crate::root::TapeRoot;
use crate::theme::theme;
use tape_core::{BlobId, TrackId};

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
    /// Downloaded, before its row says it is here. No action.
    Downloaded,
    /// Its download failed in this session. A click retries.
    Failed { reason: String },
    /// It was here and is gone. A click downloads it again.
    Missing { holders: Vec<String> },
    /// Not here, and no device can provide it now. No action.
    Unavailable { holders: Vec<String> },
}

/// Static status icon for a track row during rail scrubbing: returns a
/// direct-painted `(Icon, color, size)` when possible, or a fallback element
/// for in-progress transfers.
pub(crate) fn scrub_static_icon(
    track: &TrackRowViewModel,
    providing_devices: &[String],
) -> Result<(Icon, gpui::Rgba, f32), (AnyElement, f32)> {
    let t = theme();
    let symbol = match &track.file {
        TrackFile::Local(_) => (Icon::Check, t.icon_muted),
        TrackFile::Remote => {
            let downloadable = track
                .reported_on
                .iter()
                .any(|holder| providing_devices.iter().any(|id| *id == holder.device_id));
            if downloadable {
                (Icon::TrayDown, t.text_primary)
            } else {
                (Icon::Disconnected, t.icon_disabled)
            }
        }
        TrackFile::Pending | TrackFile::Downloading => {
            return Err((progress_ring(13., None, t.accent).into_any_element(), 13.));
        }
        TrackFile::Failed(_) => (Icon::Warning, t.danger_text),
        TrackFile::Missing => (Icon::CircleAlert, t.warning),
    };
    Ok((symbol.0, symbol.1, 14.))
}

pub(crate) fn file_status(
    track: &TrackRowViewModel,
    devices: &[DeviceViewModel],
    downloads: &DownloadsViewModel,
) -> FileStatus {
    let names = || track.reported_on.iter().map(|h| h.name.clone()).collect();
    match &track.file {
        TrackFile::Local(_) => FileStatus::Local,
        // A short download may end before its row says it started.
        TrackFile::Pending | TrackFile::Downloading
            if (track.blob).is_some_and(|blob| downloads.finished.contains(&blob)) =>
        {
            FileStatus::Downloaded
        }
        TrackFile::Pending => FileStatus::Pending,
        TrackFile::Missing => FileStatus::Missing { holders: names() },
        TrackFile::Failed(reason) => FileStatus::Failed {
            reason: reason.clone(),
        },
        TrackFile::Downloading => FileStatus::Downloading {
            bytes: (downloads.running.iter())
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
        FileStatus::Downloaded => ("Downloaded", Vec::new()),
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

impl FileStatus {
    pub(crate) fn acts(&self) -> bool {
        !matches!(self, Self::Downloaded | Self::Unavailable { .. })
    }

    pub(crate) fn is_transferring(&self) -> bool {
        matches!(self, Self::Pending | Self::Downloading { .. })
    }

    pub(crate) fn tooltip(&self, window: &mut Window, cx: &mut App) -> AnyView {
        let (title, lines) = tooltip_text(self);
        Tooltip::builder(
            SharedString::new_static(title),
            lines.into_iter().map(SharedString::from).collect(),
        )(window, cx)
    }

    /// Static SVG icon when this status does not need an animated element.
    pub(crate) fn static_icon(&self, hovered: bool) -> Option<(Icon, gpui::Rgba, f32)> {
        let t = theme();
        let (glyph, color) = match self {
            Self::Local => (Icon::Check, t.icon_muted),
            Self::Downloadable { .. } => (Icon::TrayDown, t.text_primary),
            Self::Pending | Self::Downloading { .. } if hovered => (Icon::Close, t.text_primary),
            Self::Failed { .. } => (Icon::Warning, t.danger_text),
            Self::Missing { .. } => (Icon::CircleAlert, t.warning),
            Self::Unavailable { .. } => (Icon::Disconnected, t.icon_disabled),
            Self::Pending | Self::Downloading { .. } | Self::Downloaded => return None,
        };
        Some((glyph, color, 14.))
    }

    pub(crate) fn is_downloading_or_done(&self) -> bool {
        matches!(
            self,
            Self::Pending | Self::Downloading { .. } | Self::Downloaded
        )
    }

    pub(crate) fn completion_indicator(id: ElementId) -> (AnyElement, f32) {
        (completion((id, "completion")).into_any_element(), 14.)
    }

    pub(crate) fn indicator(&self, id: ElementId, hovered: bool) -> (AnyElement, f32) {
        if let Some((glyph, color, size)) = self.static_icon(hovered) {
            return (icon(glyph, size, color), size);
        }
        let t = theme();
        match self {
            Self::Downloading {
                bytes: Some((received, size)),
            } => (
                progress_ring(13., Some(fraction(*received, *size)), t.accent).into_any_element(),
                13.,
            ),
            Self::Pending | Self::Downloading { .. } => (
                spinner((id, "spinner"), 13., t.accent).into_any_element(),
                13.,
            ),
            Self::Downloaded => (
                progress_ring(13., Some(1.), t.accent).into_any_element(),
                13.,
            ),
            _ => unreachable!(),
        }
    }

    /// [`Self::indicator`] as the row of `blob`'s track shows it: a download
    /// that completes while the row shows it is animated. `id` is the row's.
    pub(crate) fn row_indicator(&self, id: ElementId, blob: Option<BlobId>) -> (AnyElement, f32) {
        let (resting, size) = self.indicator(id.clone(), false);
        let indicator = RowIndicator {
            id,
            blob,
            local: *self == Self::Local,
            // A slow view may never show it downloading.
            downloading: matches!(
                self,
                Self::Pending | Self::Downloading { .. } | Self::Downloaded
            ),
            resting,
        };
        (indicator.into_any_element(), size)
    }
}

#[derive(IntoElement)]
struct RowIndicator {
    id: ElementId,
    blob: Option<BlobId>,
    local: bool,
    downloading: bool,
    resting: AnyElement,
}

impl RenderOnce for RowIndicator {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        // Kept while the row is drawn frame after frame: a row scrolled to
        // starts over.
        let seen =
            window.use_keyed_state((self.id.clone(), "seen"), cx, |_, _| SeenFile::default());
        let completing = seen.update(cx, |seen, _| {
            seen.see(self.blob, self.local, self.downloading)
        });
        if completing {
            completion((self.id, "completion")).into_any_element()
        } else {
            self.resting
        }
    }
}

/// What a row's icon last saw of its file.
#[derive(Default)]
struct SeenFile {
    blob: Option<BlobId>,
    downloading: bool,
    completing: bool,
}

impl SeenFile {
    /// Whether the file went from downloading to here while the row showed
    /// it. A row now showing another file starts over.
    fn see(&mut self, blob: Option<BlobId>, local: bool, downloading: bool) -> bool {
        let completing = self.blob == blob && local && (self.downloading || self.completing);
        *self = Self {
            blob,
            downloading,
            completing,
        };
        completing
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
        let status = file_status(track, &self.library_info_view.devices, &self.downloads_view);
        let id = id.into();
        let (indicator, _) = status.row_indicator(id.clone(), track.blob);
        let indicator = if status.is_transferring() {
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
        } else {
            indicator
        };
        let track_id = track.id.clone();
        let track_title = track.title.clone();
        let acts = status.acts();
        let tooltip_status = status.clone();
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
                        this.track_file_clicked(&status, &track_id, &track_title, window, cx);
                    }))
            })
            .child(indicator)
            .tooltip(move |window, cx| tooltip_status.tooltip(window, cx))
            .into_any_element()
    }

    pub(crate) fn track_file_clicked(
        &mut self,
        status: &FileStatus,
        track_id: &TrackId,
        title: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let scope = DownloadScope::Track(track_id.clone());
        match status {
            FileStatus::Local => self.open_removal_modal(scope, title.to_owned(), window, cx),
            FileStatus::Pending | FileStatus::Downloading { .. } => {
                self.dispatch(AppCommand::Files(FileCommand::CancelDownloads(scope)));
            }
            FileStatus::Downloadable { .. }
            | FileStatus::Failed { .. }
            | FileStatus::Missing { .. } => {
                self.request_download(scope, window, cx);
            }
            FileStatus::Downloaded | FileStatus::Unavailable { .. } => return,
        }
        cx.notify();
    }
}

#[cfg(test)]
mod tests;
