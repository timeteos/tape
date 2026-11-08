use std::path::PathBuf;
use std::sync::Arc;

use clap::Parser;
use tape_app::{AppError, PlayerFactory, TapeApp, TapeAppConfig, TapeAppServices};
use tape_player::{DesktopPlayer, Player, PlayerEvent};
use tokio::sync::mpsc;

mod importer;
mod library_storage;

#[derive(Debug, Parser)]
#[command(author, version, about = "Tape desktop app")]
struct Args {
    #[arg(value_name = "APP", default_value = "tape", hide = true)]
    app: String,

    #[arg(long)]
    db: Option<PathBuf>,

    /// Pretend to be another machine (tests). By default, the identifier
    /// the operating system gives this machine.
    #[arg(long, hide = true)]
    machine_id: Option<String>,

    /// Port to sync with other devices on; the default asks the OS for a free port.
    #[arg(long, default_value_t = 0)]
    port: u16,

    /// Do not sync with other devices.
    #[arg(long)]
    offline: bool,
}

fn main() {
    if let Err(error) = run() {
        eprintln!("tape: {error}");
        std::process::exit(1);
    }
}

fn run() -> Result<(), Box<dyn std::error::Error>> {
    let args = Args::parse();
    if args.app != "tape" {
        return Err(format!("unknown app '{}'; expected 'tape'", args.app).into());
    }

    let db_path = args.db.unwrap_or_else(default_device_db_path);
    eprintln!("[tape] using device database {}", db_path.display());
    let mut config = TapeAppConfig::new(args.machine_id.unwrap_or_else(machine_id), db_path);
    config.network_port = (!args.offline).then_some(args.port);
    config.discovery = Some(tape_network::discovery::DiscoveryConfig::default());
    let files_path = config.files_path.clone();
    let app = TapeApp::open_with_services(
        config,
        TapeAppServices {
            library_storage: Arc::new(library_storage::DesktopLibraryStorageService::new(
                files_path,
            )),
            player: Arc::new(DesktopPlayerFactory),
            importer: Some(Arc::new(importer::DesktopImporter)),
            notifications: tape_notifications::platform("com.tape.desktop"),
            ..TapeAppServices::default()
        },
    )?;
    tape_ui::run(app)?;
    Ok(())
}

/// The identifier the operating system gives this machine. The app only
/// compares its hash with the one stored next to the device id, to notice
/// that its data directory moved to another machine.
fn machine_id() -> String {
    os_machine_id()
        .filter(|id| !id.is_empty())
        .or_else(|| {
            eprintln!("[tape] no machine id found; falling back to the host name");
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

struct DesktopPlayerFactory;

impl PlayerFactory for DesktopPlayerFactory {
    fn create(&self) -> Result<(Box<dyn Player>, mpsc::UnboundedReceiver<PlayerEvent>), AppError> {
        let (events, receiver) = mpsc::unbounded_channel();
        let player = DesktopPlayer::new(events)
            .map_err(|error| AppError::new(format!("audio output error: {error}")))?;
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

fn xdg_data_home() -> Option<PathBuf> {
    std::env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .or_else(|| home().map(|home| home.join(".local").join("share")))
}

#[cfg(not(target_os = "macos"))]
fn data_home() -> Option<PathBuf> {
    xdg_data_home()
}

#[cfg(target_os = "macos")]
fn data_home() -> Option<PathBuf> {
    let application_support = home()?.join("Library").join("Application Support");
    // Earlier builds used the XDG location on macOS too. Keep using it while
    // it holds a database and the macOS location does not, rather than
    // moving a library under the user's feet.
    let legacy = xdg_data_home();
    if let Some(legacy) = legacy.filter(|legacy| {
        legacy.join("tape").join("device.db").exists()
            && !application_support.join("tape").join("device.db").exists()
    }) {
        eprintln!(
            "[tape] using the database from a previous version in {}",
            legacy.join("tape").display()
        );
        return Some(legacy);
    }
    Some(application_support)
}

fn home() -> Option<PathBuf> {
    std::env::var_os("HOME").map(PathBuf::from)
}
