use std::path::PathBuf;

use clap::Parser;
use directories::ProjectDirs;
use tape_app::{TapeApp, TapeAppConfig};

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

    let db_path = args.db.unwrap_or_else(default_db_path);
    let config = TapeAppConfig::new(args.device_id, db_path);
    let app = TapeApp::open(config)?;
    tape_ui::run(app)?;
    Ok(())
}

fn default_db_path() -> PathBuf {
    ProjectDirs::from("", "", "tape")
        .map(|dirs| dirs.data_local_dir().join("catalog.db"))
        .unwrap_or_else(|| PathBuf::from("./data/catalog.db"))
}
