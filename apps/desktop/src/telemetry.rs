//! The telemetry ping: when the first library of a launch opens, then once a
//! day while the app runs (Settings shows it: [`preview`]), this build, its system and hardware and the
//! library's counts ([`tape_app::Telemetry`]) go to Tape's telemetry
//! endpoint, if this binary was built to send it ([`ENABLED`]) and the
//! device's settings do not turn it off. The endpoint (`infra/ingest`) stores
//! it in S3; its request format is at the top of
//! `infra/ingest/telemetry/index.mjs`.

use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::time::Duration;

use chrono::Offset;
use gpui::{AsyncApp, WeakEntity};
use serde::Serialize;
use tape_app::{TapeApp, Telemetry};

use crate::bug_report::{app_version, os_version};
use crate::root::TapeRoot;

/// `tofu -chdir=infra/ingest output telemetry_url`
const ENDPOINT: &str = "https://k67yk3isjzjqllbxybdd6725yi0nuyir.lambda-url.eu-west-3.on.aws/";

/// Whether this binary sends the ping: chosen when it is compiled, by
/// setting `TAPE_SEND_TELEMETRY` (`build.rs`). CI sets it for the builds it
/// publishes; other builds never send it.
pub(crate) const ENABLED: bool = cfg!(tape_send_telemetry);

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
    if let Err(error) = std::fs::write(marker, b"") {
        log::info!("cannot write {}: {error}", marker.display());
    }
    clean
}

/// Sends the ping when the first library opens, then again every day while
/// the app runs. A day when no library is open, or when the device's
/// settings turn telemetry off, sends nothing.
pub(crate) async fn run(app: TapeApp, root: WeakEntity<TapeRoot>, cx: &mut AsyncApp) {
    send_ping(&app, &root, Kind::Startup, cx).await;
    loop {
        cx.background_executor().timer(DAILY).await;
        send_ping(&app, &root, Kind::Daily, cx).await;
    }
}

async fn send_ping(app: &TapeApp, root: &WeakEntity<TapeRoot>, kind: Kind, cx: &mut AsyncApp) {
    let on = root
        .read_with(cx, |root, _| root.settings.telemetry)
        .unwrap_or(false);
    if !on {
        return;
    }
    let library = match app.telemetry().await {
        Ok(library) => library,
        Err(error) => {
            log::info!("telemetry not sent: {error}");
            return;
        }
    };
    let display = cx
        .update(|cx| cx.windows().first().copied())
        .and_then(|window| window.update(cx, |_, window, _| Display::of(window)).ok());
    let ping = Ping::new(kind, library, display);
    // A failure concerns only telemetry, not the app: no warning.
    match app.run_on_runtime(async move { send(&ping).await }).await {
        Ok(Ok(())) => log::info!("telemetry sent"),
        Ok(Err(error)) => log::info!("telemetry not sent: {error}"),
        Err(error) => log::info!("telemetry not sent: {error}"),
    }
}

/// The ping this device would send at startup, as indented JSON: to show
/// the user, whether telemetry is on or not.
pub(crate) async fn preview(app: &TapeApp, display: Display) -> Result<String, String> {
    let library = app.telemetry().await.map_err(|error| error.to_string())?;
    serde_json::to_string_pretty(&Ping::new(Kind::Startup, library, Some(display)))
        .map_err(|error| error.to_string())
}

#[derive(Debug, Clone, Copy, Serialize)]
#[serde(rename_all = "lowercase")]
enum Kind {
    /// The first library of a launch opened.
    Startup,
    /// A day passed with the app open.
    Daily,
}

/// What the window knows of the graphics card and the screen.
#[derive(Debug, Default)]
pub(crate) struct Display {
    gpu: Option<String>,
    gpu_driver: Option<String>,
    gpu_software: Option<bool>,
    scale: f32,
}

impl Display {
    pub(crate) fn of(window: &gpui::Window) -> Self {
        // GPUI reads the graphics card on Linux and Windows, not on macOS.
        let specs = window.gpu_specs();
        Self {
            gpu: specs.as_ref().map(|specs| specs.device_name.clone()),
            gpu_driver: specs
                .as_ref()
                .map(|specs| format!("{} {}", specs.driver_name, specs.driver_info))
                .map(|driver| driver.trim().to_owned()),
            gpu_software: specs.as_ref().map(|specs| specs.is_software_emulated),
            scale: window.scale_factor(),
        }
    }
}

#[derive(Debug, Serialize)]
struct Ping {
    kind: Kind,
    #[serde(flatten)]
    library: Telemetry,
    app_version: String,
    platform: &'static str,
    os_version: Option<String>,
    timezone: Option<String>,
    utc_offset_minutes: i32,
    locale: Option<String>,
    /// At startup: whether the previous run quit normally.
    previous_run_clean: Option<bool>,
    cpu_cores: Option<u32>,
    memory_bytes: Option<u64>,
    gpu: Option<String>,
    gpu_driver: Option<String>,
    gpu_software: Option<bool>,
    display_scale: Option<f32>,
}

impl Ping {
    fn new(kind: Kind, library: Telemetry, display: Option<Display>) -> Self {
        let offset = chrono::Local::now().offset().fix().local_minus_utc();
        let display = display.unwrap_or_default();
        let shown = display.scale > 0.;
        Self {
            kind,
            library,
            app_version: app_version(),
            platform: std::env::consts::OS,
            os_version: os_version().clone(),
            timezone: iana_time_zone::get_timezone().ok(),
            utc_offset_minutes: offset / 60,
            locale: sys_locale::get_locale(),
            previous_run_clean: match kind {
                Kind::Startup => PREVIOUS_RUN_CLEAN.get().copied(),
                Kind::Daily => None,
            },
            cpu_cores: std::thread::available_parallelism()
                .ok()
                .map(|cores| cores.get() as u32),
            memory_bytes: memory_bytes(),
            gpu: display.gpu.map(|gpu| truncated(gpu, 128)),
            gpu_driver: display.gpu_driver.map(|driver| truncated(driver, 128)),
            gpu_software: display.gpu_software,
            display_scale: shown.then_some(display.scale),
        }
    }
}

fn truncated(mut text: String, chars: usize) -> String {
    if let Some((at, _)) = text.char_indices().nth(chars) {
        text.truncate(at);
    }
    text
}

/// The machine's memory.
#[cfg(target_os = "linux")]
fn memory_bytes() -> Option<u64> {
    let info = std::fs::read_to_string("/proc/meminfo").ok()?;
    let line = info.lines().find(|line| line.starts_with("MemTotal:"))?;
    let kib: u64 = line.split_whitespace().nth(1)?.parse().ok()?;
    Some(kib * 1024)
}

#[cfg(target_os = "macos")]
fn memory_bytes() -> Option<u64> {
    let output = std::process::Command::new("sysctl")
        .args(["-n", "hw.memsize"])
        .output()
        .ok()?;
    String::from_utf8(output.stdout).ok()?.trim().parse().ok()
}

#[cfg(not(any(target_os = "linux", target_os = "macos")))]
fn memory_bytes() -> Option<u64> {
    None
}

/// Sends the ping. Needs a Tokio runtime: run it with
/// [`TapeApp::run_on_runtime`].
async fn send(ping: &Ping) -> Result<(), String> {
    let body = serde_json::to_vec(ping).map_err(|error| error.to_string())?;
    let response = crate::http::client()?
        .post(ENDPOINT)
        .header(reqwest::header::CONTENT_TYPE, "application/json")
        .body(body)
        .send()
        .await
        .map_err(|error| error.to_string())?;
    let status = response.status();
    if status.is_success() {
        return Ok(());
    }
    let answer = response.text().await.unwrap_or_default();
    Err(format!("refused ({status}): {answer}"))
}

#[cfg(test)]
mod tests;
