//! What the desktop adds to the telemetry ping (`tape_app::TelemetryClient`):
//! its release, system, whether the previous run quit, and the window's
//! graphics card and scale. Tape sends it when the first library of a launch
//! opens, then once a day while the app runs. Settings shows it: [`client`]
//! and `TapeApp::telemetry_preview`.

use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::time::Duration;

use gpui::AsyncApp;
use tape_app::{PingKind, TapeApp, TelemetryClient};

use crate::bug_report::{app_version, os_version};

/// How long the app waits between two pings while it stays open.
const DAILY: Duration = Duration::from_secs(24 * 60 * 60);

/// The file that says the app is running, next to the device database.
const RUN_MARKER: &str = "running";

static PREVIOUS_RUN_CLEAN: OnceLock<bool> = OnceLock::new();
static RUN_MARKER_PATH: OnceLock<PathBuf> = OnceLock::new();

/// Marks this run as started, in `data_dir`, and remembers whether the
/// previous one quit: its marker still there means it crashed, was killed,
/// or the machine stopped. [`end_run`] removes the marker on quitting.
pub(crate) fn start_run(data_dir: &Path) {
    let marker = data_dir.join(RUN_MARKER);
    let _ = PREVIOUS_RUN_CLEAN.set(begin_run(&marker));
    let _ = RUN_MARKER_PATH.set(marker);
}

/// The app quits normally: the next run will find no marker.
pub(crate) fn end_run() {
    if let Some(marker) = RUN_MARKER_PATH.get()
        && let Err(error) = std::fs::remove_file(marker)
    {
        log::info!("cannot remove {}: {error}", marker.display());
    }
}

/// Whether `marker` was absent, and leaves it in place.
fn begin_run(marker: &Path) -> bool {
    let clean = !marker.exists();
    let write_marker = || {
        if let Some(parent) = marker.parent().filter(|path| !path.as_os_str().is_empty()) {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::write(marker, b"")
    };
    if let Err(error) = write_marker() {
        log::info!("cannot write {}: {error}", marker.display());
    }
    clean
}

/// Sends the startup ping, then a daily one while the app runs. Tape
/// checks the build and the device's settings, and waits for a library.
pub(crate) async fn run(app: TapeApp, cx: &mut AsyncApp) {
    send(&app, PingKind::Startup, cx);
    loop {
        cx.background_executor().timer(DAILY).await;
        send(&app, PingKind::Daily, cx);
    }
}

fn send(app: &TapeApp, kind: PingKind, cx: &mut AsyncApp) {
    let window = cx
        .update(|cx| cx.windows().first().copied())
        .and_then(|window| window.update(cx, |_, window, _| client(window)).ok());
    app.send_telemetry(kind, window.unwrap_or_else(client_without_window));
}

/// What this app and `window` add to a ping.
pub(crate) fn client(window: &gpui::Window) -> TelemetryClient {
    // GPUI reads the graphics card on Linux and Windows, not on macOS.
    let specs = window.gpu_specs();
    TelemetryClient {
        gpu: specs.as_ref().map(|specs| specs.device_name.clone()),
        gpu_driver: specs
            .as_ref()
            .map(|specs| format!("{} {}", specs.driver_name, specs.driver_info))
            .map(|driver| driver.trim().to_owned()),
        gpu_software: specs.as_ref().map(|specs| specs.is_software_emulated),
        display_scale: Some(window.scale_factor()),
        ..client_without_window()
    }
}

fn client_without_window() -> TelemetryClient {
    TelemetryClient {
        app_version: app_version(),
        os_version: os_version().clone(),
        previous_run_clean: PREVIOUS_RUN_CLEAN.get().copied(),
        ..TelemetryClient::default()
    }
}

#[cfg(test)]
mod tests;
