//! Drive two real devices without a window, to test pairing, syncing,
//! finding each other again and downloading between two machines.
//!
//! On the first machine (it has the music):
//!
//! ```text
//! cargo run -p tape-app --example lan_probe -- host /tmp/probe-host testdata/simple_track
//! ```
//!
//! It creates a library, imports the folder, shows a pairing code, then
//! serves for a while. On the second machine:
//!
//! ```text
//! cargo run -p tape-app --example lan_probe -- join /tmp/probe-join XXXX-XXXX
//! ```
//!
//! It joins with the code, waits for the library, downloads every file and
//! checks that each one hashes to its name (files are stored under their
//! BLAKE3 hash). Then it keeps syncing, printing tags as they arrive.
//!
//! To check that the devices find each other again when an address
//! changes, stop the host and run, on the first machine:
//!
//! ```text
//! cargo run -p tape-app --example lan_probe -- tag /tmp/probe-host 47480 moved
//! ```
//!
//! It reopens the library on another port and creates the tag `moved`: the
//! joining device knows only the old port, so it can only receive the tag
//! after discovery finds the host.
//!
//! That host reaches the joining device at the address it remembers. For
//! discovery alone, move both: stop the joining device, reopen it on
//! another port waiting for a tag, then move the host again:
//!
//! ```text
//! cargo run -p tape-app --example lan_probe -- wait-tag /tmp/probe-join 47491 again
//! cargo run -p tape-app --example lan_probe -- tag /tmp/probe-host 47481 again
//! ```
//!
//! Lines starting with `[probe]` are the results; `[probe] FAIL` means the
//! test failed.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use tape_app::{
    AppCommand, AppResult, ArtworkThumbnailSpec, CatalogViewModel, DownloadScope,
    LibraryStorageFuture, LibraryStorageService, SetupCommand, StateView, TapeApp, TapeAppConfig,
    TapeAppServices, TapeMode, TrackAvailability,
};
use tape_core::BlobId;
use tokio::sync::watch;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let result = match args.iter().map(String::as_str).collect::<Vec<_>>()[..] {
        ["host", dir, music] => host(Path::new(dir), Path::new(music)),
        ["join", dir, code] => join(Path::new(dir), code),
        ["tag", dir, port, name] => tag(Path::new(dir), port.parse().expect("a port"), name),
        ["wait-tag", dir, port, name] => {
            wait_tag(Path::new(dir), port.parse().expect("a port"), name)
        }
        _ => Err("usage: lan_probe host <dir> <music> | join <dir> <code> | \
             tag <dir> <port> <name> | wait-tag <dir> <port> <name>"
            .to_owned()),
    };
    if let Err(message) = result {
        println!("[probe] FAIL {message}");
        std::process::exit(1);
    }
}

fn host(dir: &Path, music: &Path) -> Result<(), String> {
    let app = open(dir, "Probe host", tape_network::lan::DEFAULT_PORT)?;
    let StateView::Setup(setup) = app.view_state() else {
        return Err(format!(
            "{} already holds a library; use a fresh folder",
            dir.display()
        ));
    };
    let sessions = app.watch_session();
    setup
        .commands
        .dispatch(SetupCommand::CreateLibrary {
            name: "Probe".to_owned(),
        })
        .map_err(|error| error.message)?;
    wait(
        sessions,
        Duration::from_secs(30),
        "the library",
        |session| session.mode == TapeMode::App,
    )?;
    let view = app_view(&app)?;
    view.commands
        .dispatch(AppCommand::ImportPath(
            music.canonicalize().map_err(|e| e.to_string())?,
        ))
        .map_err(|error| error.message)?;
    let tracks = wait_stable_tracks(&view.views.catalog.updates, "the import")?;
    println!("[probe] imported {tracks} tracks");

    view.commands
        .dispatch(AppCommand::InviteDevice)
        .map_err(|error| error.message)?;
    let info = wait(
        view.views.library_info.updates.clone(),
        Duration::from_secs(10),
        "a pairing code",
        |info| info.invitation_code.is_some(),
    )?;
    println!("[probe] CODE {}", info.invitation_code.unwrap_or_default());
    let info = wait(
        view.views.library_info.updates.clone(),
        Duration::from_secs(300),
        "the other device to join",
        |info| info.devices.len() == 2,
    )?;
    println!(
        "[probe] joined: {}",
        info.devices_message.unwrap_or_default()
    );
    serve(&app, Duration::from_secs(600));
    Ok(())
}

fn join(dir: &Path, code: &str) -> Result<(), String> {
    // Another port only to run both ends on one machine.
    let port = std::env::var("PROBE_PORT")
        .ok()
        .and_then(|port| port.parse().ok())
        .unwrap_or(tape_network::lan::DEFAULT_PORT);
    let app = open(dir, "Probe join", port)?;
    let StateView::Setup(setup) = app.view_state() else {
        return Err(format!(
            "{} already holds a library; use a fresh folder",
            dir.display()
        ));
    };
    let sessions = app.watch_session();
    let started = Instant::now();
    setup
        .commands
        .dispatch(SetupCommand::JoinLibrary {
            code: code.to_owned(),
        })
        .map_err(|error| error.message)?;
    wait(sessions, Duration::from_secs(60), "joining", |session| {
        session.mode == TapeMode::App
    })?;
    println!("[probe] joined in {:.1}s", started.elapsed().as_secs_f32());
    let view = app_view(&app)?;
    let tracks = wait_stable_tracks(&view.views.catalog.updates, "the first sync")?;
    println!("[probe] synced {tracks} tracks");

    let started = Instant::now();
    view.commands
        .dispatch(AppCommand::Download(DownloadScope::Library))
        .map_err(|error| error.message)?;
    let info = wait(
        view.views.library_info.updates.clone(),
        Duration::from_secs(600),
        "the downloads",
        |info| {
            let downloads = &info.downloads;
            downloads.done + downloads.failed > 0 && downloads.waiting + downloads.running == 0
        },
    )?;
    let downloads = info.downloads;
    let seconds = started.elapsed().as_secs_f64();
    println!(
        "[probe] downloaded {} files, {} failed, {:.1} MB in {seconds:.1}s ({:.1} MB/s)",
        downloads.done,
        downloads.failed,
        downloads.bytes_done as f64 / 1e6,
        downloads.bytes_done as f64 / 1e6 / seconds.max(0.001)
    );
    if downloads.failed > 0 {
        return Err(format!("downloads failed: {:?}", downloads.failures));
    }

    // Every track plays from a local file whose content hashes to its name.
    view.commands
        .dispatch(AppCommand::RefreshLibrary)
        .map_err(|error| error.message)?;
    let catalog = wait(
        view.views.catalog.updates.clone(),
        Duration::from_secs(10),
        "every track to be local",
        |catalog| {
            rows(catalog)
                .iter()
                .all(|availability| matches!(availability, TrackAvailability::Local(_)))
        },
    )?;
    for availability in rows(&catalog) {
        let TrackAvailability::Local(path) = availability else {
            unreachable!()
        };
        let bytes = std::fs::read(&path).map_err(|e| format!("{}: {e}", path.display()))?;
        let hash = blake3::hash(&bytes).to_hex().to_string();
        let stem = path
            .file_stem()
            .and_then(|stem| stem.to_str())
            .unwrap_or("");
        if stem != hash {
            return Err(format!("{} does not hash to its name", path.display()));
        }
    }
    println!("[probe] OK every file is local and checked");

    // Keep syncing, to see edits (and the host moving) arrive.
    let mut tags = view.views.tags.updates.clone();
    let until = Instant::now() + Duration::from_secs(900);
    let runtime = small_runtime();
    let mut seen = Vec::new();
    while Instant::now() < until {
        let names: Vec<String> = tags
            .borrow()
            .tags
            .iter()
            .map(|tag| tag.name.clone())
            .collect();
        for name in names {
            if !seen.contains(&name) {
                println!("[probe] tag arrived: {name}");
                seen.push(name);
            }
        }
        let _ = runtime
            .block_on(async { tokio::time::timeout(Duration::from_secs(5), tags.changed()).await });
    }
    Ok(())
}

fn tag(dir: &Path, port: u16, name: &str) -> Result<(), String> {
    let app = open(dir, "Probe host", port)?;
    let view = app_view(&app)?;
    println!("[probe] reopened on port {port}");
    view.commands
        .dispatch(AppCommand::CreateTag {
            name: name.to_owned(),
            track_id: None,
        })
        .map_err(|error| error.message)?;
    // Synced once the other device shows as synced after the tag.
    let tagged_at = now_ms();
    let info = wait(
        view.views.library_info.updates.clone(),
        Duration::from_secs(600),
        "the other device to sync",
        |info| {
            info.devices.iter().any(|device| {
                !device.this_device
                    && device
                        .sync
                        .last_synced_at_ms
                        .is_some_and(|at| at >= tagged_at)
            })
        },
    )?;
    let other = info.devices.iter().find(|device| !device.this_device);
    println!(
        "[probe] OK synced with {} after moving",
        other.map(|device| device.name.as_str()).unwrap_or("?")
    );
    serve(&app, Duration::from_secs(60));
    Ok(())
}

/// Reopen the library on `port` and wait for the tag `name` to arrive.
fn wait_tag(dir: &Path, port: u16, name: &str) -> Result<(), String> {
    let app = open(dir, "Probe join", port)?;
    let view = app_view(&app)?;
    println!("[probe] reopened on port {port}, waiting for the tag {name}");
    let started = Instant::now();
    wait(
        view.views.tags.updates.clone(),
        Duration::from_secs(600),
        &format!("the tag {name}"),
        |tags| tags.tags.iter().any(|tag| tag.name == name),
    )?;
    println!(
        "[probe] OK the tag {name} arrived after {:.1}s",
        started.elapsed().as_secs_f32()
    );
    serve(&app, Duration::from_secs(30));
    Ok(())
}

fn open(dir: &Path, name: &str, port: u16) -> Result<TapeApp, String> {
    std::fs::create_dir_all(dir).map_err(|error| error.to_string())?;
    let machine = std::fs::read_to_string("/etc/machine-id").unwrap_or_else(|_| name.to_owned());
    let mut config = TapeAppConfig::new(machine.trim(), dir.join("device.db"));
    config.device_name = name.to_owned();
    config.network_port = Some(port);
    config.discovery = Some(tape_network::discovery::DiscoveryConfig::default());
    TapeApp::open_with_services(
        config,
        TapeAppServices {
            library_storage: Arc::new(FolderStorage {
                root: dir.join("files"),
            }),
            ..TapeAppServices::default()
        },
    )
    .map_err(|error| error.message)
}

fn app_view(app: &TapeApp) -> Result<tape_app::CommandView<AppCommand, tape_app::AppView>, String> {
    match app.view_state() {
        StateView::App(view) => Ok(view),
        StateView::Error(message) => Err(message),
        _ => Err("the app is not open on a library".to_owned()),
    }
}

/// Print how syncing stands now and then, while the other device works.
fn serve(app: &TapeApp, duration: Duration) {
    let until = Instant::now() + duration;
    while Instant::now() < until {
        if let Ok(view) = app_view(app) {
            let info = view.views.library_info.updates.borrow().clone();
            for device in info.devices.iter().filter(|device| !device.this_device) {
                println!(
                    "[probe] {}: last synced {:?}, problem {:?}",
                    device.name, device.sync.last_synced_at_ms, device.sync.problem
                );
            }
        }
        std::thread::sleep(Duration::from_secs(15));
    }
}

fn rows(catalog: &CatalogViewModel) -> Vec<TrackAvailability> {
    match catalog {
        CatalogViewModel::Tracks(view) => view
            .rows
            .iter()
            .map(|row| row.availability.clone())
            .collect(),
        _ => Vec::new(),
    }
}

/// Wait until the track list is non-empty and has not changed for two
/// seconds; returns how many tracks it has.
fn wait_stable_tracks(
    catalog: &watch::Receiver<CatalogViewModel>,
    what: &str,
) -> Result<usize, String> {
    let until = Instant::now() + Duration::from_secs(120);
    let mut last = (0, Instant::now());
    while Instant::now() < until {
        let count = rows(&catalog.borrow()).len();
        if count != last.0 {
            last = (count, Instant::now());
        } else if count > 0 && last.1.elapsed() >= Duration::from_secs(2) {
            return Ok(count);
        }
        std::thread::sleep(Duration::from_millis(200));
    }
    Err(format!("timed out waiting for {what}"))
}

fn wait<T: Clone>(
    mut receiver: watch::Receiver<T>,
    timeout: Duration,
    what: &str,
    predicate: impl FnMut(&T) -> bool,
) -> Result<T, String> {
    small_runtime().block_on(async move {
        match tokio::time::timeout(timeout, receiver.wait_for(predicate)).await {
            Ok(Ok(value)) => Ok(value.clone()),
            Ok(Err(_)) => Err(format!("the app closed while waiting for {what}")),
            Err(_) => Err(format!("timed out waiting for {what}")),
        }
    })
}

fn small_runtime() -> tokio::runtime::Runtime {
    tokio::runtime::Builder::new_current_thread()
        .enable_time()
        .build()
        .expect("a runtime")
}

fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|elapsed| elapsed.as_millis() as u64)
        .unwrap_or(0)
}

/// Files under `<root>/<kind>/<hash>.<extension>`.
struct FolderStorage {
    root: PathBuf,
}

impl FolderStorage {
    fn path(&self, kind: &str, blob_id: &BlobId, extension: Option<&str>) -> PathBuf {
        let stem = blob_id.0.strip_prefix("blake3:").unwrap_or(&blob_id.0);
        let name = match extension {
            Some(extension) => format!("{stem}.{extension}"),
            None => stem.to_owned(),
        };
        self.root.join(kind).join(name)
    }
}

impl LibraryStorageService for FolderStorage {
    fn ensure_roots<'a>(&'a self) -> LibraryStorageFuture<'a, AppResult<()>> {
        Box::pin(async move {
            for kind in ["audio", "artwork"] {
                std::fs::create_dir_all(self.root.join(kind))
                    .map_err(|error| tape_app::AppError::new(error.to_string()))?;
            }
            Ok(())
        })
    }

    fn artwork_thumbnail_specs(&self) -> Vec<ArtworkThumbnailSpec> {
        Vec::new()
    }

    fn audio_path(&self, blob_id: &BlobId, extension: Option<&str>) -> PathBuf {
        self.path("audio", blob_id, extension)
    }

    fn audio_uri(&self, blob_id: &BlobId, extension: Option<&str>) -> String {
        self.audio_path(blob_id, extension).display().to_string()
    }

    fn artwork_original_path(&self, blob_id: &BlobId, extension: Option<&str>) -> PathBuf {
        self.path("artwork", blob_id, extension)
    }

    fn artwork_original_uri(&self, blob_id: &BlobId, extension: Option<&str>) -> String {
        self.artwork_original_path(blob_id, extension)
            .display()
            .to_string()
    }

    fn artwork_thumbnail_path(&self, blob_id: &BlobId, _spec: ArtworkThumbnailSpec) -> PathBuf {
        self.path("thumbnails", blob_id, None)
    }

    fn artwork_thumbnail_uri(&self, blob_id: &BlobId, spec: ArtworkThumbnailSpec) -> String {
        self.artwork_thumbnail_path(blob_id, spec)
            .display()
            .to_string()
    }
}
