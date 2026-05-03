use std::path::PathBuf;
use std::sync::Arc;

use clap::Parser;
use directories::ProjectDirs;
use tape_app::{
    AppShell, AppShellConfig, AppShellServices, NativeAppStorage, RustConnectionService,
};

#[derive(Debug, Parser)]
#[command(author, version, about = "Tape desktop bootstrap UI")]
struct Args {
    #[arg(long)]
    db: Option<PathBuf>,

    #[arg(long, default_value = "desktop")]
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
    let db_path = args.db.unwrap_or_else(default_db_path);
    let config = AppShellConfig::new(args.device_id, db_path);
    let app = AppShell::open(config.clone(), |catalog| {
        let playback = Arc::new(tape_playback::PlaybackService::new(catalog)?);
        let storage = Arc::new(NativeAppStorage::new(
            config.db_path.clone(),
            config.files_path.clone(),
            artwork_cache_dir_for_db(&config.db_path),
        ));
        let connection = Arc::new(RustConnectionService::with_identity(
            config.device_id.0.clone(),
            config.device_id.clone(),
            config.device_name.clone(),
        )?);
        Ok(AppShellServices::new(playback, storage, connection))
    })?;
    tape_ui::run(app)?;
    Ok(())
}

fn default_db_path() -> PathBuf {
    ProjectDirs::from("", "", "tape")
        .map(|dirs| dirs.data_local_dir().join("catalog.db"))
        .unwrap_or_else(|| PathBuf::from("./data/catalog.db"))
}

fn artwork_cache_dir_for_db(db_path: &std::path::Path) -> PathBuf {
    let stem = db_path
        .file_stem()
        .and_then(|stem| stem.to_str())
        .filter(|stem| !stem.is_empty())
        .unwrap_or("catalog");

    db_path
        .parent()
        .map(|parent| parent.join(format!("{stem}.artwork")))
        .unwrap_or_else(|| PathBuf::from(format!("{stem}.artwork")))
}
