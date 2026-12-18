//! The telemetry ping: what a device tells Tape's developers about itself
//! and the open library, at startup (and, on desktop, once a day): counts,
//! its build and system, and pseudonymous ids, never names, titles or paths.
//! Only a build compiled to send it does ([`TELEMETRY_ENABLED`]), and only
//! when the device's settings allow it (`DeviceSettings::telemetry`). The
//! apps add what only they know ([`TelemetryClient`]). The endpoint
//! (`infra/ingest`) stores it in S3; its request format is at the top of
//! `infra/ingest/telemetry/index.mjs`.

use std::sync::Weak;
use std::time::Duration;

use chrono::Offset;
use serde::Serialize;
use tape_core::{LibraryId, TrackFilter};
use tokio::sync::watch;

use crate::AppResult;
use crate::state::app::AppState;
use crate::tape::{Session, TapeAppInner, TapeState};

/// Whether this build sends the ping: chosen when it is compiled, by setting
/// `TAPE_SEND_TELEMETRY` (`build.rs`). CI sets it for the builds it
/// publishes; other builds never send it.
pub const TELEMETRY_ENABLED: bool = cfg!(tape_send_telemetry);

/// `tofu -chdir=infra/ingest output telemetry_url`
const ENDPOINT: &str = "https://k67yk3isjzjqllbxybdd6725yi0nuyir.lambda-url.eu-west-3.on.aws/";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum PingKind {
    /// The first library of a launch opened.
    Startup,
    /// A day passed with the app open.
    Daily,
}

/// What the app running Tape adds to a ping: its build, and what it knows
/// of the machine that Tape does not.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct TelemetryClient {
    /// The release, e.g. "v2026.12.14-45", or "dev".
    pub app_version: String,
    pub os_version: Option<String>,
    /// At startup: whether the previous run quit normally.
    pub previous_run_clean: Option<bool>,
    pub gpu: Option<String>,
    pub gpu_driver: Option<String>,
    /// The GPU is emulated on the processor.
    pub gpu_software: Option<bool>,
    /// The window's scale factor, or on a phone the screen's density.
    pub display_scale: Option<f32>,
}

/// The library's part of a ping.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub(crate) struct LibraryCounts {
    /// Drawn at random the first time this device makes a ping; used for
    /// nothing else.
    pub(crate) install_id: String,
    /// The library's id, hashed ([`library_hash`]): the same on every device
    /// of the library, without sending the id its devices sync with.
    pub(crate) library: String,
    pub(crate) tracks: u32,
    /// Tracks whose audio file is on this device.
    pub(crate) local_tracks: u32,
    /// The size of the library's audio files, counted per track.
    pub(crate) library_bytes: u64,
    /// The size of those on this device.
    pub(crate) local_bytes: u64,
    /// The operations in the library's log.
    pub(crate) operations: u64,
    /// The members of the library, this device included.
    pub(crate) devices: u32,
    /// The libraries on this device.
    pub(crate) libraries: u32,
    /// This device keeps the whole library (automatic downloads).
    pub(crate) auto_download_library: bool,
    /// The tags whose tracks this device keeps (automatic downloads).
    pub(crate) auto_download_tags: u32,
    /// The size of the disk the library's files go to, and its free space,
    /// when they can be read.
    pub(crate) disk_bytes: Option<u64>,
    pub(crate) disk_free_bytes: Option<u64>,
}

/// The request's body: one flat object of the endpoint's fields.
#[derive(Debug, Serialize)]
pub(crate) struct Ping {
    kind: PingKind,
    #[serde(flatten)]
    library: LibraryCounts,
    app_version: String,
    platform: &'static str,
    os_version: Option<String>,
    timezone: Option<String>,
    utc_offset_minutes: i32,
    locale: Option<String>,
    previous_run_clean: Option<bool>,
    device_model: Option<String>,
    cpu: Option<String>,
    cpu_cores: Option<u32>,
    memory_bytes: Option<u64>,
    gpu: Option<String>,
    gpu_driver: Option<String>,
    gpu_software: Option<bool>,
    display_scale: Option<f32>,
}

impl Ping {
    fn new(kind: PingKind, library: LibraryCounts, client: TelemetryClient) -> Self {
        let offset = chrono::Local::now().offset().fix().local_minus_utc();
        let hardware = hardware::Hardware::read();
        Self {
            kind,
            library,
            app_version: truncated(client.app_version, 64),
            platform: std::env::consts::OS,
            os_version: client.os_version.map(|os| truncated(os, 128)),
            timezone: iana_time_zone::get_timezone().ok(),
            utc_offset_minutes: offset / 60,
            locale: sys_locale::get_locale().map(|locale| truncated(locale, 64)),
            previous_run_clean: match kind {
                PingKind::Startup => client.previous_run_clean,
                PingKind::Daily => None,
            },
            device_model: hardware.device_model.map(|model| truncated(model, 128)),
            cpu: hardware.cpu.map(|cpu| truncated(cpu, 128)),
            cpu_cores: hardware.cpu_cores,
            memory_bytes: hardware.memory_bytes,
            gpu: client.gpu.map(|gpu| truncated(gpu, 128)),
            gpu_driver: client.gpu_driver.map(|driver| truncated(driver, 128)),
            gpu_software: client.gpu_software,
            display_scale: client
                .display_scale
                .filter(|scale| *scale > 0. && *scale <= 16.),
        }
    }
}

/// Sends the ping once a library is open: at once, or when one opens. Gives
/// up if the app closes first, if the device's settings turn telemetry off,
/// or if the endpoint cannot be reached. A failure concerns only telemetry,
/// not the app: it is logged, not reported.
pub(crate) async fn send_when_open(
    app: Weak<TapeAppInner>,
    mut session: watch::Receiver<Session>,
    kind: PingKind,
    client: TelemetryClient,
) {
    let state = loop {
        session.borrow_and_update();
        let Some(app) = app.upgrade() else {
            return;
        };
        if let TapeState::App(state) = app.state.current() {
            break state;
        }
        drop(app);
        if session.changed().await.is_err() {
            return;
        }
    };
    if !state.device.settings.read(|settings| settings.telemetry) {
        return;
    }
    let ping = match ping(&state, kind, client).await {
        Ok(ping) => ping,
        Err(error) => {
            log::info!("telemetry not sent: {error}");
            return;
        }
    };
    drop(state);
    match send(&ping).await {
        Ok(()) => log::info!("telemetry sent"),
        Err(error) => log::info!("telemetry not sent: {error}"),
    }
}

/// The ping the open library would send now.
pub(crate) async fn ping(
    state: &AppState,
    kind: PingKind,
    client: TelemetryClient,
) -> AppResult<Ping> {
    Ok(Ping::new(kind, library_counts(state).await?, client))
}

async fn library_counts(state: &AppState) -> AppResult<LibraryCounts> {
    let catalog = &state.library.catalog;
    let files = catalog.collection_files(&TrackFilter::All).await?;
    let operations = catalog.operation_count().await?;
    let store = &state.device.store;
    let library = &state.library.info.library_id;
    let (auto_download_library, auto_download_tags) =
        state
            .device
            .settings
            .read(|settings| match settings.auto_downloads.get(library) {
                Some(crate::AutoDownload::All) => (true, 0),
                Some(crate::AutoDownload::Tags(tags)) => (false, tags.len()),
                None => (false, 0),
            });
    let folder = crate::files::downloads::files_folder(&state.library);
    Ok(LibraryCounts {
        install_id: store.telemetry_install_id().await?,
        library: library_hash(library),
        tracks: files.tracks,
        local_tracks: files.local,
        library_bytes: files.bytes,
        local_bytes: files.local_bytes,
        operations,
        devices: state.library_info.read(|info| info.devices.len()) as u32,
        libraries: store.libraries().await?.len() as u32,
        auto_download_library,
        auto_download_tags: auto_download_tags as u32,
        disk_bytes: folder.as_ref().and_then(|f| fs4::total_space(f).ok()),
        disk_free_bytes: folder.as_ref().and_then(|f| fs4::available_space(f).ok()),
    })
}

async fn send(ping: &Ping) -> Result<(), String> {
    let body = serde_json::to_vec(ping).map_err(|error| error.to_string())?;
    let client = reqwest::Client::builder()
        .user_agent("Tape (+https://gitlab.com/timete_OS/tape)")
        .connect_timeout(Duration::from_secs(15))
        .timeout(Duration::from_secs(30))
        .build()
        .map_err(|error| error.to_string())?;
    let response = client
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

/// 16 hex digits of a keyed hash of the library's id.
pub(crate) fn library_hash(library: &LibraryId) -> String {
    let hash = blake3::derive_key("tape telemetry library id", library.0.as_bytes());
    hash[..8].iter().map(|byte| format!("{byte:02x}")).collect()
}

fn truncated(mut text: String, chars: usize) -> String {
    if let Some((at, _)) = text.char_indices().nth(chars) {
        text.truncate(at);
    }
    text
}

mod hardware;
#[cfg(test)]
pub(crate) mod tests;
