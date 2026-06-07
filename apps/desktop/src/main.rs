use std::path::PathBuf;
use std::sync::Arc;

use clap::Parser;
use tape_app::{AppError, AudioBackendFactory, TapeApp, TapeAppConfig, TapeAppServices};
use tape_core::{DeviceId, NodeId};
use tape_playback::{AudioBackend, RodioAudioBackend};
use tape_replication::RustConnectionService;

mod file_transfer;
mod library_storage;

#[derive(Debug, Parser)]
#[command(author, version, about = "Tape desktop app")]
struct Args {
    #[arg(value_name = "APP", default_value = "tape", hide = true)]
    app: String,

    #[arg(long)]
    db: Option<PathBuf>,

    #[arg(long, alias = "device_id", default_value = "desktop")]
    device_id: String,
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

    let db_path = args.db.unwrap_or_else(default_config_db_path);
    eprintln!("[tape] using config database {}", db_path.display());
    let config = TapeAppConfig::new(args.device_id, db_path);
    let files_path = config.files_path.clone();
    let connection = RustConnectionService::with_identity(
        NodeId(format!("node:{}", config.device_id)),
        DeviceId(config.device_id.clone()),
        config.device_name.clone(),
    )?;
    let app = TapeApp::open_with_services(
        config,
        TapeAppServices {
            connection: Arc::new(connection),
            file_transfer: Arc::new(file_transfer::DesktopFileTransferService::new()),
            library_storage: Arc::new(library_storage::DesktopLibraryStorageService::new(
                files_path,
            )),
            audio_backend: Arc::new(DesktopAudioBackendFactory),
        },
    )?;
    tape_ui::run(app)?;
    Ok(())
}

struct DesktopAudioBackendFactory;

impl AudioBackendFactory for DesktopAudioBackendFactory {
    fn create(&self) -> Result<Box<dyn AudioBackend>, AppError> {
        RodioAudioBackend::new()
            .map(|backend| Box::new(backend) as Box<dyn AudioBackend>)
            .map_err(|error| AppError::new(format!("audio output error: {error}")))
    }
}

fn default_config_db_path() -> PathBuf {
    std::env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .or_else(|| {
            std::env::var_os("HOME")
                .map(PathBuf::from)
                .map(|home| home.join(".local").join("share"))
        })
        .map(|data_home| data_home.join("tape").join("config.db"))
        .unwrap_or_else(|| PathBuf::from("./data/config.db"))
}
