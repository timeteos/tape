use std::path::PathBuf;
use std::sync::Arc;

use clap::Parser;
use tape_app::{PlayerFactory, TapeApp, TapeAppConfig, TapeAppServices};
use tape_player::desktop::{AirPlaySpeakers, OutputSelection};
use tape_player::{DesktopPlayer, NewPlayer};
use tokio::sync::mpsc;

mod importer;
mod library_storage;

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
    let args = Args::parse();
    if args.app != "tape" {
        return Err(format!("unknown app '{}'; expected 'tape'", args.app).into());
    }

    let db_path = args.db.clone().unwrap_or_else(default_device_db_path);
    let files_dir = tape_ui::files_dir::resolve(&db_path, args.db.is_some());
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
            player: Arc::new(DesktopPlayerFactory(outputs.clone())),
            importer: Some(Arc::new(importer::DesktopImporter)),
            notifications: tape_notifications::platform(notification_app_id()),
            ..TapeAppServices::default()
        },
    )?;
    let speakers = AirPlaySpeakers::start(outputs.clone())
        .inspect_err(|error| log::warn!("AirPlay discovery unavailable: {error}"))
        .ok();
    if let Some(restart_target) = tape_ui::run(app, files_dir, outputs, speakers, !args.offline)? {
        relaunch(&restart_target)?;
    }
    Ok(())
}

#[cfg(unix)]
fn relaunch(exe: &std::path::Path) -> Result<(), Box<dyn std::error::Error>> {
    use std::os::unix::process::CommandExt;

    log::info!("restarting Tape into updated binary {}", exe.display());
    let error = std::process::Command::new(exe)
        .args(std::env::args_os().skip(1))
        .exec();
    Err(format!("failed to restart Tape ({}): {error}", exe.display()).into())
}

#[cfg(not(unix))]
fn relaunch(exe: &std::path::Path) -> Result<(), Box<dyn std::error::Error>> {
    std::process::Command::new(exe)
        .args(std::env::args_os().skip(1))
        .spawn()?;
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
    let output = std::process::Command::new("reg")
        .args([
            "query",
            r"HKLM\SOFTWARE\Microsoft\Cryptography",
            "/v",
            "MachineGuid",
        ])
        .output()
        .ok()?;
    let text = String::from_utf8(output.stdout).ok()?;
    let line = text.lines().find(|line| line.contains("MachineGuid"))?;
    line.split_whitespace().last().map(str::to_owned)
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
/// `~/.local/share/tape`), and `~/Library/Application Support/tape` on macOS.
/// Library files live beside it.
fn default_device_db_path() -> PathBuf {
    data_home()
        .map(|data_home| data_home.join("tape").join("device.db"))
        .unwrap_or_else(|| PathBuf::from("./data/device.db"))
}

#[cfg(not(target_os = "macos"))]
fn data_home() -> Option<PathBuf> {
    tape_ui::xdg_data_home()
}

#[cfg(target_os = "macos")]
fn data_home() -> Option<PathBuf> {
    std::env::var_os("HOME").map(|home| PathBuf::from(home).join("Library/Application Support"))
}

fn notification_app_id() -> &'static str {
    if cfg!(target_os = "linux") {
        tape_ui::DESKTOP_APP_ID
    } else {
        "com.tape.desktop"
    }
}
