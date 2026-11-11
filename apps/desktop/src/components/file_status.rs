use gpui::prelude::*;
use gpui::{Context, SharedString, div, px};
use tape_app::{
    AppCommand, DeviceViewModel, DownloadScope, FileStatus as TrackFile, RunningFile, SyncProblem,
    TrackRowViewModel,
};

use crate::components::progress_ring::progress_ring;
use crate::components::tooltip::Tooltip;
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
    /// Asked for: waiting, or running with bytes received of its size. A
    /// click cancels.
    Downloading { bytes: Option<(u64, u64)> },
    /// Its download failed in this session. A click retries.
    Failed { reason: String },
    /// It was here and is gone. A click downloads it again.
    Missing { holders: Vec<String> },
    /// Not here, and no device can provide it now. No action.
    Unavailable { holders: Vec<String> },
}

/// A device can provide files if its last sync attempt reached it. The
/// progress of a running sync says nothing: it is set before connecting.
fn can_provide(device: &DeviceViewModel) -> bool {
    device.sync.last_synced_at_ms.is_some()
        && matches!(device.sync.problem, None | Some(SyncProblem::ClockAhead))
}

pub(crate) fn file_status(
    track: &TrackRowViewModel,
    devices: &[DeviceViewModel],
    running: &[RunningFile],
) -> FileStatus {
    let names = || track.reported_on.iter().map(|h| h.name.clone()).collect();
    match &track.file {
        TrackFile::Local(_) => FileStatus::Local,
        TrackFile::Missing => FileStatus::Missing { holders: names() },
        TrackFile::Failed(reason) => FileStatus::Failed {
            reason: reason.clone(),
        },
        TrackFile::Downloading => FileStatus::Downloading {
            bytes: (running.iter())
                .find(|file| Some(&file.blob) == track.blob.as_ref())
                .map(|file| (file.received, file.size)),
        },
        TrackFile::Remote => {
            let from: Vec<String> = (track.reported_on.iter())
                .filter(|holder| {
                    (devices.iter())
                        .any(|device| device.id == holder.device_id && can_provide(device))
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
            &self.library_info_view.downloads.running,
        );
        let id = id.into();
        let (title, lines) = tooltip_text(&status);
        let lines: Vec<SharedString> = lines.into_iter().map(SharedString::from).collect();
        let icon = match &status {
            FileStatus::Local => Self::icon_image_colored(Icon::Check, 14., t.icon_muted),
            FileStatus::Downloadable { .. } => {
                Self::icon_image_colored(Icon::CloudDownload, 14., t.text_primary)
            }
            FileStatus::Downloading { bytes } => {
                let fraction = bytes.map(|(received, size)| fraction(received, size));
                // The ring gives way to a cross on hover.
                let group = SharedString::from(format!("{id:?}"));
                div()
                    .size_full()
                    .relative()
                    .flex()
                    .items_center()
                    .justify_center()
                    .group(group.clone())
                    .child(
                        div()
                            .group_hover(group.clone(), |style| style.opacity(0.))
                            .child(progress_ring(13., fraction, t.accent)),
                    )
                    .child(
                        div()
                            .absolute()
                            .size_full()
                            .flex()
                            .items_center()
                            .justify_center()
                            .opacity(0.)
                            .group_hover(group, |style| style.opacity(1.))
                            .child(Self::icon_image_colored(Icon::Close, 14., t.text_primary)),
                    )
                    .into_any_element()
            }
            FileStatus::Failed { .. } => {
                Self::icon_image_colored(Icon::Warning, 14., t.danger_text)
            }
            FileStatus::Missing { .. } => {
                Self::icon_image_colored(Icon::CircleAlert, 14., t.warning)
            }
            FileStatus::Unavailable { .. } => {
                Self::icon_image_colored(Icon::Disconnected, 14., t.icon_disabled)
            }
        };
        let track_id = track.id.clone();
        let track_title = track.title.clone();
        let acts = !matches!(status, FileStatus::Unavailable { .. });
        div()
            .id(id)
            .w(px(20.))
            .h(px(20.))
            .flex_none()
            .rounded_sm()
            .flex()
            .items_center()
            .justify_center()
            .when(acts, |this| {
                this.cursor_pointer()
                    .hover(|style| style.bg(theme().ghost_hover))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        cx.stop_propagation();
                        let scope = DownloadScope::Track(track_id.clone());
                        match &status {
                            FileStatus::Local => {
                                this.open_removal_modal(scope, track_title.clone(), cx)
                            }
                            FileStatus::Downloading { .. } => {
                                this.dispatch(AppCommand::CancelDownloads(scope))
                            }
                            FileStatus::Downloadable { .. }
                            | FileStatus::Failed { .. }
                            | FileStatus::Missing { .. } => this.request_download(scope, cx),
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
mod tests {
    use super::*;
    use tape_app::{DeviceSyncViewModel, FileHolder, SyncProgressViewModel};
    use tape_core::{BlobId, TrackId};

    fn track(file: TrackFile, holders: &[(&str, &str)]) -> TrackRowViewModel {
        TrackRowViewModel {
            id: TrackId("t".to_owned()),
            title: String::new(),
            artist: String::new(),
            album: None,
            artwork_path: None,
            duration_ms: None,
            blob: Some(BlobId("b".to_owned())),
            file,
            reported_on: holders
                .iter()
                .map(|(id, name)| FileHolder {
                    device_id: (*id).to_owned(),
                    name: (*name).to_owned(),
                })
                .collect(),
        }
    }

    fn device(id: &str, name: &str, sync: DeviceSyncViewModel) -> DeviceViewModel {
        DeviceViewModel {
            id: id.to_owned(),
            peer: format!("peer-{id}"),
            name: name.to_owned(),
            this_device: false,
            sync,
        }
    }

    fn synced() -> DeviceSyncViewModel {
        DeviceSyncViewModel {
            last_synced_at_ms: Some(1),
            ..Default::default()
        }
    }

    fn with_problem(problem: SyncProblem) -> DeviceSyncViewModel {
        DeviceSyncViewModel {
            last_synced_at_ms: Some(1),
            problem: Some(problem),
            ..Default::default()
        }
    }

    fn unavailable(holders: &[&str]) -> FileStatus {
        FileStatus::Unavailable {
            holders: holders.iter().map(|name| (*name).to_owned()).collect(),
        }
    }

    fn status(track: &TrackRowViewModel, devices: &[DeviceViewModel]) -> FileStatus {
        file_status(track, devices, &[])
    }

    #[test]
    fn a_local_file_is_local_whatever_the_holders() {
        let local = TrackFile::Local(std::path::PathBuf::from("/a.mp3"));
        let track = track(local, &[("1", "Laptop")]);
        let devices = [device("1", "Laptop", synced())];
        assert_eq!(status(&track, &devices), FileStatus::Local);
    }

    #[test]
    fn a_remote_file_nobody_reported_is_unavailable() {
        let track = track(TrackFile::Remote, &[]);
        assert_eq!(status(&track, &[]), unavailable(&[]));
    }

    #[test]
    fn only_the_reachable_holders_are_listed() {
        let track = track(TrackFile::Remote, &[("1", "Laptop"), ("2", "Phone")]);
        let devices = [
            device("1", "Laptop", synced()),
            device("2", "Phone", with_problem(SyncProblem::Unreachable)),
        ];
        assert_eq!(
            status(&track, &devices),
            FileStatus::Downloadable {
                from: vec!["Laptop".to_owned()]
            }
        );
    }

    #[test]
    fn holders_that_cannot_provide_the_file_keep_their_names() {
        let cannot = [
            with_problem(SyncProblem::Unreachable),
            with_problem(SyncProblem::LibraryNotOpen),
            with_problem(SyncProblem::Interrupted),
            with_problem(SyncProblem::Failed("boom".to_owned())),
            DeviceSyncViewModel::default(),
            DeviceSyncViewModel {
                progress: Some(SyncProgressViewModel::default()),
                ..Default::default()
            },
        ];
        let track = track(TrackFile::Remote, &[("1", "Laptop")]);
        for sync in cannot {
            let devices = [device("1", "Laptop", sync.clone())];
            assert_eq!(
                status(&track, &devices),
                unavailable(&["Laptop"]),
                "{sync:?}"
            );
        }
        // A holder that is no longer a member.
        assert_eq!(status(&track, &[]), unavailable(&["Laptop"]));
    }

    #[test]
    fn a_clock_ahead_still_comes_from_a_connection() {
        let track = track(TrackFile::Remote, &[("1", "Laptop")]);
        let devices = [device("1", "Laptop", with_problem(SyncProblem::ClockAhead))];
        assert_eq!(
            status(&track, &devices),
            FileStatus::Downloadable {
                from: vec!["Laptop".to_owned()]
            }
        );
    }

    #[test]
    fn holders_are_matched_by_id_not_by_name() {
        let track = track(TrackFile::Remote, &[("1", "iPhone"), ("2", "iPhone")]);
        let devices = [
            device("1", "iPhone", with_problem(SyncProblem::Unreachable)),
            device("2", "iPhone", synced()),
        ];
        assert_eq!(
            status(&track, &devices),
            FileStatus::Downloadable {
                from: vec!["iPhone".to_owned()]
            }
        );
    }

    #[test]
    fn a_missing_file_is_missing_even_with_a_reachable_holder() {
        let track = track(TrackFile::Missing, &[("1", "Laptop")]);
        let devices = [device("1", "Laptop", synced())];
        assert_eq!(
            status(&track, &devices),
            FileStatus::Missing {
                holders: vec!["Laptop".to_owned()]
            }
        );
    }

    #[test]
    fn a_download_shows_its_bytes_once_it_runs() {
        let track = track(TrackFile::Downloading, &[]);
        assert_eq!(status(&track, &[]), FileStatus::Downloading { bytes: None });
        let running = [
            RunningFile {
                blob: BlobId("other".to_owned()),
                title: String::new(),
                received: 1,
                size: 2,
            },
            RunningFile {
                blob: BlobId("b".to_owned()),
                title: String::new(),
                received: 30,
                size: 120,
            },
        ];
        assert_eq!(
            file_status(&track, &[], &running),
            FileStatus::Downloading {
                bytes: Some((30, 120))
            }
        );
        assert_eq!(fraction(30, 120), 0.25);
        assert_eq!(fraction(5, 0), 0.0);
    }

    #[test]
    fn a_failed_download_keeps_its_reason() {
        let track = track(TrackFile::Failed("Laptop did not answer".to_owned()), &[]);
        let failed = status(&track, &[]);
        assert_eq!(
            failed,
            FileStatus::Failed {
                reason: "Laptop did not answer".to_owned()
            }
        );
        let (title, lines) = tooltip_text(&failed);
        assert_eq!(title, "Download failed");
        assert_eq!(lines, ["Laptop did not answer", "Click to retry"]);
    }

    #[test]
    fn the_tooltip_has_a_title_and_one_line_per_name() {
        let missing = FileStatus::Missing {
            holders: vec!["Laptop".to_owned()],
        };
        let (title, lines) = tooltip_text(&missing);
        assert_eq!(title, "This file is gone from this device");
        assert_eq!(lines, ["Also on", "Laptop", "Click to download it again"]);
        let (title, lines) = tooltip_text(&unavailable(&[]));
        assert_eq!(title, "No device has reported this file");
        assert!(lines.is_empty());
    }

    #[test]
    fn the_tooltip_says_what_a_click_does() {
        let (title, lines) = tooltip_text(&FileStatus::Local);
        assert_eq!(title, "On this device");
        assert_eq!(lines, ["Click to remove from this device"]);
        let from = vec!["Laptop".to_owned(), "Tablet".to_owned()];
        let (title, lines) = tooltip_text(&FileStatus::Downloadable { from });
        assert_eq!(title, "Available from");
        assert_eq!(lines, ["Laptop", "Tablet", "Click to download"]);
        let (title, lines) = tooltip_text(&FileStatus::Downloading {
            bytes: Some((1_500_000, 6_000_000)),
        });
        assert_eq!(title, "Downloading");
        assert_eq!(lines, ["1.5 MB of 6.0 MB", "Click to cancel"]);
    }
}
