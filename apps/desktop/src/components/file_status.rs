use gpui::prelude::*;
use gpui::{Context, SharedString, div, px};
use tape_app::{
    AppCommand, DeviceViewModel, DownloadScope, SyncProblem, TrackAvailability, TrackRowViewModel,
};

use crate::components::tooltip::Tooltip;
use crate::icons::Icon;
use crate::root::TapeRoot;
use crate::theme::theme;

/// Where a track's audio file is, and who can provide it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum FileStatus {
    /// On this device, playable.
    Local,
    /// Not here; these devices can provide it now.
    Downloadable { from: Vec<String> },
    /// Not here, and no device can provide it now. `gone`: the file was
    /// here and is lost (downloads skip it, ADR 0005).
    Unavailable { holders: Vec<String>, gone: bool },
}

/// A device can provide files if its last sync attempt reached it. The
/// progress of a running sync says nothing: it is set before connecting.
fn can_provide(device: &DeviceViewModel) -> bool {
    device.sync.last_synced_at_ms.is_some()
        && matches!(device.sync.problem, None | Some(SyncProblem::ClockAhead))
}

pub(crate) fn file_status(track: &TrackRowViewModel, devices: &[DeviceViewModel]) -> FileStatus {
    let names = || track.reported_on.iter().map(|h| h.name.clone()).collect();
    match &track.availability {
        TrackAvailability::Local(_) => FileStatus::Local,
        TrackAvailability::Missing => FileStatus::Unavailable {
            holders: names(),
            gone: true,
        },
        TrackAvailability::Remote => {
            let from: Vec<String> = track
                .reported_on
                .iter()
                .filter(|holder| {
                    devices
                        .iter()
                        .any(|device| device.id == holder.device_id && can_provide(device))
                })
                .map(|holder| holder.name.clone())
                .collect();
            if from.is_empty() {
                FileStatus::Unavailable {
                    holders: names(),
                    gone: false,
                }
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
            vec!["Click to delete from this device".to_owned()],
        ),
        FileStatus::Downloadable { from } => {
            let mut lines = from.clone();
            lines.push("Click to download".to_owned());
            ("Available from", lines)
        }
        FileStatus::Unavailable {
            holders,
            gone: false,
        } if holders.is_empty() => ("No device has reported this file", Vec::new()),
        FileStatus::Unavailable {
            holders,
            gone: false,
        } => ("On devices that cannot be reached now", holders.clone()),
        FileStatus::Unavailable {
            holders,
            gone: true,
        } => {
            let mut lines = Vec::new();
            if !holders.is_empty() {
                lines.push("Also on".to_owned());
                lines.extend(holders.iter().cloned());
            }
            ("This file is gone from this device", lines)
        }
    }
}

impl TapeRoot {
    /// The status icon at the far left of a track row. Downloadable: a click
    /// downloads the track. Local: a click asks to delete the file from this
    /// device. Unavailable: no action. A click does not reach the row.
    pub(crate) fn file_status_icon(
        &self,
        id: impl Into<gpui::ElementId>,
        track: &TrackRowViewModel,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        let t = theme();
        let status = file_status(track, &self.library_info_view.devices);
        let (icon, color) = match status {
            FileStatus::Local => (Icon::Check, t.icon_muted),
            FileStatus::Downloadable { .. } => (Icon::CloudDownload, t.text_primary),
            FileStatus::Unavailable { .. } => (Icon::Disconnected, t.icon_disabled),
        };
        let (title, lines) = tooltip_text(&status);
        let lines: Vec<SharedString> = lines.into_iter().map(SharedString::from).collect();
        let track_id = track.id.clone();
        let title_of_track = track.title.clone();
        let holders: Vec<String> = track.reported_on.iter().map(|h| h.name.clone()).collect();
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
                        match &status {
                            FileStatus::Downloadable { .. } => this.dispatch(AppCommand::Download(
                                DownloadScope::Track(track_id.clone()),
                            )),
                            FileStatus::Local => this.open_delete_file_modal(
                                track_id.clone(),
                                title_of_track.clone(),
                                holders.clone(),
                            ),
                            FileStatus::Unavailable { .. } => {}
                        }
                        cx.notify();
                    }))
            })
            .child(Self::icon_image_colored(icon, 14., color))
            .tooltip(Tooltip::builder(SharedString::new_static(title), lines))
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tape_app::{DeviceSyncViewModel, FileHolder, SyncProgressViewModel};
    use tape_core::TrackId;

    fn track(availability: TrackAvailability, holders: &[(&str, &str)]) -> TrackRowViewModel {
        TrackRowViewModel {
            id: TrackId("t".to_owned()),
            title: String::new(),
            artist: String::new(),
            album: None,
            tag_ids: Vec::new(),
            artwork_path: None,
            duration_ms: None,
            availability,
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

    fn unavailable(holders: &[&str], gone: bool) -> FileStatus {
        FileStatus::Unavailable {
            holders: holders.iter().map(|name| (*name).to_owned()).collect(),
            gone,
        }
    }

    #[test]
    fn a_local_file_is_local_whatever_the_holders() {
        let local = TrackAvailability::Local(std::path::PathBuf::from("/a.mp3"));
        let track = track(local, &[("1", "Laptop")]);
        let devices = [device("1", "Laptop", synced())];
        assert_eq!(file_status(&track, &devices), FileStatus::Local);
    }

    #[test]
    fn a_remote_file_nobody_reported_is_unavailable() {
        let track = track(TrackAvailability::Remote, &[]);
        assert_eq!(file_status(&track, &[]), unavailable(&[], false));
    }

    #[test]
    fn only_the_reachable_holders_are_listed() {
        let track = track(
            TrackAvailability::Remote,
            &[("1", "Laptop"), ("2", "Phone")],
        );
        let devices = [
            device("1", "Laptop", synced()),
            device("2", "Phone", with_problem(SyncProblem::Unreachable)),
        ];
        assert_eq!(
            file_status(&track, &devices),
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
        let track = track(TrackAvailability::Remote, &[("1", "Laptop")]);
        for sync in cannot {
            let devices = [device("1", "Laptop", sync.clone())];
            assert_eq!(
                file_status(&track, &devices),
                unavailable(&["Laptop"], false),
                "{sync:?}"
            );
        }
        // A holder that is no longer a member.
        assert_eq!(file_status(&track, &[]), unavailable(&["Laptop"], false));
    }

    #[test]
    fn a_clock_ahead_still_comes_from_a_connection() {
        let track = track(TrackAvailability::Remote, &[("1", "Laptop")]);
        let devices = [device("1", "Laptop", with_problem(SyncProblem::ClockAhead))];
        assert_eq!(
            file_status(&track, &devices),
            FileStatus::Downloadable {
                from: vec!["Laptop".to_owned()]
            }
        );
    }

    #[test]
    fn holders_are_matched_by_id_not_by_name() {
        let track = track(
            TrackAvailability::Remote,
            &[("1", "iPhone"), ("2", "iPhone")],
        );
        let devices = [
            device("1", "iPhone", with_problem(SyncProblem::Unreachable)),
            device("2", "iPhone", synced()),
        ];
        assert_eq!(
            file_status(&track, &devices),
            FileStatus::Downloadable {
                from: vec!["iPhone".to_owned()]
            }
        );
    }

    #[test]
    fn a_missing_file_is_gone_even_with_a_reachable_holder() {
        let track = track(TrackAvailability::Missing, &[("1", "Laptop")]);
        let devices = [device("1", "Laptop", synced())];
        assert_eq!(
            file_status(&track, &devices),
            unavailable(&["Laptop"], true)
        );
    }

    #[test]
    fn the_tooltip_has_a_title_and_one_line_per_name() {
        let (title, lines) = tooltip_text(&unavailable(&["Laptop"], true));
        assert_eq!(title, "This file is gone from this device");
        assert_eq!(lines, ["Also on", "Laptop"]);
        let (title, lines) = tooltip_text(&unavailable(&[], false));
        assert_eq!(title, "No device has reported this file");
        assert!(lines.is_empty());
    }

    #[test]
    fn the_tooltip_says_what_a_click_does() {
        let (title, lines) = tooltip_text(&FileStatus::Local);
        assert_eq!(title, "On this device");
        assert_eq!(lines, ["Click to delete from this device"]);
        let from = vec!["Laptop".to_owned(), "Tablet".to_owned()];
        let (title, lines) = tooltip_text(&FileStatus::Downloadable { from });
        assert_eq!(title, "Available from");
        assert_eq!(lines, ["Laptop", "Tablet", "Click to download"]);
    }
}
