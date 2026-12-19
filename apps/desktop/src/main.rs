// Release builds open no console window next to Tape's own on Windows. Their
// logs and `--version` then print nowhere: debug builds keep the console.
#![cfg_attr(
    all(target_os = "windows", not(debug_assertions)),
    windows_subsystem = "windows"
)]

use std::path::PathBuf;
use std::sync::Arc;

use clap::Parser;
use tape_app::{PlayerFactory, TapeApp, TapeAppConfig, TapeAppServices};
use tape_player::desktop::{AirPlaySpeakers, OutputSelection};
use tape_player::{DesktopPlayer, NewPlayer};
use tokio::sync::mpsc;

mod importer;
mod library_storage;
mod volume;

#[derive(Debug, Parser)]
#[command(author, version = tape_ui::updater::cli_version(), about = "Tape desktop app")]
struct Args {
    #[arg(value_name = "APP", default_value = "tape", hide = true)]
    app: String,

    #[arg(long)]
    db: Option<PathBuf>,

    /// Pretend to be another machine (tests). By default, the identifier
    /// the operating system gives this machine.
    #[arg(long, hide = true)]
    machine_id: Option<String>,

    /// Do not sync with other devices.
    #[arg(long)]
    offline: bool,
}

fn main() {
    tape_ui::logging::init();
    if let Err(error) = run() {
        log::error!("{error}");
        std::process::exit(1);
    }
}

fn run() -> Result<(), Box<dyn std::error::Error>> {
    #[cfg(all(target_os = "windows", target_arch = "x86_64"))]
    if tape_ui::updater::windows_startup()? {
        return Ok(());
    }

    let args = Args::parse();
    if args.app != "tape" {
        return Err(format!("unknown app '{}'; expected 'tape'", args.app).into());
    }

    let explicit_db = args.db.is_some();
    let db_path = match args.db {
        Some(path) => path,
        None => default_device_db_path()?,
    };
    #[cfg(target_os = "windows")]
    let db_path = std::path::absolute(db_path)?;
    let files_dir = tape_ui::files_dir::resolve(&db_path, explicit_db);
    log::info!(
        "using device database {} (files: {})",
        db_path.display(),
        files_dir.current.display()
    );
    let mut config = TapeAppConfig::new(args.machine_id.unwrap_or_else(machine_id), db_path);
    config.files_path = files_dir.current.clone();
    config.sync = !args.offline;
    config.opens_on_home = true;
    // Tall desktop windows with compact rows can show 50+ tracks at once.
    config.rail_rows = 64;
    // Fast initial screen window (~10 viewports) so opening a listing paints quickly
    // while typical wheel scrolling stays inside it; deeper scrolling expands to MAX_ROWS.
    config.initial_window_rows = 288;
    config.discovery = Some(tape_network::discovery::DiscoveryConfig::default());
    let files_path = config.files_path.clone();
    let outputs = OutputSelection::default();
    let app = TapeApp::open_with_services(
        config,
        TapeAppServices {
            library_storage: Arc::new(library_storage::DesktopLibraryStorageService::new(
                files_path,
            )),
            volume: Some(Arc::new(volume::DesktopVolume(outputs.clone()))),
            player: Arc::new(DesktopPlayerFactory(outputs.clone())),
            importer: Some(Arc::new(importer::DesktopImporter)),
            notifications: tape_notifications::platform(notification_app_id()),
            ..TapeAppServices::default()
        },
    )?;
    let speakers = AirPlaySpeakers::start(outputs.clone())
        .inspect_err(|error| log::warn!("AirPlay discovery unavailable: {error}"))
        .ok();
    if let Some(update) = tape_ui::run(app, files_dir, outputs, speakers, !args.offline)? {
        update.finish()?;
    }
    Ok(())
}

/// The identifier the operating system gives this machine. The app only
/// compares its hash with the one stored next to the device id, to notice
/// that its data directory moved to another machine.
fn machine_id() -> String {
    os_machine_id()
        .filter(|id| !id.is_empty())
        .or_else(|| {
            log::warn!("no machine id found; falling back to the host name");
            std::env::var("HOSTNAME")
                .or_else(|_| std::env::var("COMPUTERNAME"))
                .ok()
        })
        .unwrap_or_default()
}

#[cfg(target_os = "linux")]
fn os_machine_id() -> Option<String> {
    ["/etc/machine-id", "/var/lib/dbus/machine-id"]
        .iter()
        .find_map(|path| std::fs::read_to_string(path).ok())
        .map(|id| id.trim().to_owned())
}

#[cfg(target_os = "macos")]
fn os_machine_id() -> Option<String> {
    let output = std::process::Command::new("ioreg")
        .args(["-rd1", "-c", "IOPlatformExpertDevice"])
        .output()
        .ok()?;
    let text = String::from_utf8(output.stdout).ok()?;
    let line = text.lines().find(|line| line.contains("IOPlatformUUID"))?;
    line.rsplit('"').nth(1).map(str::to_owned)
}

#[cfg(target_os = "windows")]
fn os_machine_id() -> Option<String> {
    windows_registry::LOCAL_MACHINE
        .open(r"SOFTWARE\Microsoft\Cryptography")
        .ok()?
        .get_string("MachineGuid")
        .ok()
}

#[cfg(not(any(target_os = "linux", target_os = "macos", target_os = "windows")))]
fn os_machine_id() -> Option<String> {
    None
}

struct DesktopPlayerFactory(OutputSelection);

impl PlayerFactory for DesktopPlayerFactory {
    fn create(&self) -> Result<NewPlayer, String> {
        let (events, receiver) = mpsc::unbounded_channel();
        let player = DesktopPlayer::new(events, &self.0)
            .map_err(|error| format!("audio output error: {error}"))?;
        Ok((Box::new(player), receiver))
    }
}

/// The default device database: `$XDG_DATA_HOME/tape` (or
/// `~/.local/share/tape`), `~/Library/Application Support/tape` on macOS,
/// or `%LOCALAPPDATA%\tape` on Windows.
/// Library files live beside it.
fn default_device_db_path() -> std::io::Result<PathBuf> {
    let path = data_home().map(|data_home| data_home.join("tape").join("device.db"));
    #[cfg(target_os = "windows")]
    let path =
        path.ok_or_else(|| std::io::Error::other("LOCALAPPDATA must contain an absolute path"));
    #[cfg(not(target_os = "windows"))]
    let path = Ok(path.unwrap_or_else(|| PathBuf::from("./data/device.db")));
    path
}

#[cfg(not(any(target_os = "macos", target_os = "windows")))]
fn data_home() -> Option<PathBuf> {
    tape_ui::xdg_data_home()
}

#[cfg(target_os = "windows")]
fn data_home() -> Option<PathBuf> {
    tape_ui::local_app_data()
}

#[cfg(target_os = "macos")]
fn data_home() -> Option<PathBuf> {
    std::env::var_os("HOME").map(|home| PathBuf::from(home).join("Library/Application Support"))
}

fn notification_app_id() -> &'static str {
    if cfg!(target_os = "macos") {
        "com.tape.desktop"
    } else {
        tape_ui::DESKTOP_APP_ID
    }
}
