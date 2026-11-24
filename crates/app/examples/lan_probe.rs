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
//! cargo run -p tape-app --example lan_probe -- join /tmp/probe-join XXXX-XXXX-XXXX
//! ```
//!
//! It joins with the code, finishes the onboarding at once, and prints, with
//! the seconds since it started: pairing done, first sync done (the
//! library is opening), the app state entered, the catalog's track count and
//! when the covers are all there. With `download` after the code, it then
//! downloads every file and checks that each one hashes to its name (files
//! are stored under their BLAKE3 hash), and keeps syncing, printing tags as
//! they arrive.
//!
//! To time a join against an existing library (for instance a big one),
//! serve it from its device database, as the desktop app's `--db`:
//!
//! ```text
//! cargo run -p tape-app --example lan_probe -- invite /path/to/device.db
//! ```
//!
//! It prints `[probe] code XXXX-XXXX-XXXX` (a new one when a code is used
//! or has expired) and serves until killed.
//!
//! To check that the devices find each other again when an address
//! changes, stop the host and run, on the first machine:
//!
//! ```text
//! cargo run -p tape-app --example lan_probe -- tag /tmp/probe-host moved
//! ```
//!
//! It reopens the library, on the new port the OS gives it, and creates the
//! tag `moved`: the joining device knows only the old port, so it can only
//! receive the tag after discovery finds the host.
//!
//! That host reaches the joining device at the address it remembers. For
//! discovery alone, move both: stop the joining device, reopen it waiting
//! for a tag, then move the host again:
//!
//! ```text
//! cargo run -p tape-app --example lan_probe -- wait-tag /tmp/probe-join again
//! cargo run -p tape-app --example lan_probe -- tag /tmp/probe-host again
//! ```
//!
//! Lines starting with `[probe]` are the results; `[probe] FAIL` means the
//! test failed.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use tape_app::{
    AppCommand, ArtworkThumbnailSpec, CatalogCommand, CatalogViewModel, DeviceCommand,
    DownloadScope, FileCommand, FileStatus, ImportCommand, JoiningViewModel, LibraryStorageService,
    OnboardingCommand, StateView, TagCommand, TapeApp, TapeAppConfig, TapeAppServices, TapeMode,
};
use tape_core::BlobId;
use tokio::sync::watch;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let result = match args.iter().map(String::as_str).collect::<Vec<_>>()[..] {
        ["host", dir, music] => host(Path::new(dir), Path::new(music)),
        ["join", dir, code] => join(Path::new(dir), code, false),
        ["join", dir, code, "download"] => join(Path::new(dir), code, true),
        ["invite", db] => invite(Path::new(db)),
        ["tag", dir, name] => tag(Path::new(dir), name),
        ["wait-tag", dir, name] => wait_tag(Path::new(dir), name),
        _ => Err(
            "usage: lan_probe host <dir> <music> | join <dir> <code> [download] | \
             invite <device-db-path> | tag <dir> <name> | wait-tag <dir> <name>"
                .to_owned(),
        ),
    };
    if let Err(message) = result {
        println!("[probe] FAIL {message}");
        std::process::exit(1);
    }
}

fn host(dir: &Path, music: &Path) -> Result<(), String> {
    let app = open(dir, "Probe host")?;
    let StateView::Onboarding(onboarding) = app.view_state() else {
        return Err(format!(
            "{} already holds a library; use a fresh folder",
            dir.display()
        ));
    };
    let sessions = app.watch_session();
    onboarding
        .commands
        .dispatch(OnboardingCommand::CreateLibrary {
            name: "Probe".to_owned(),
        })
        .map_err(|error| error.to_string())?;
    wait(
        sessions,
        Duration::from_secs(30),
        "the library",
        |session| session.mode == TapeMode::App,
    )?;
    let view = app_view(&app)?;
    view.commands
        .dispatch(AppCommand::Imports(ImportCommand::ImportPath(
            music.canonicalize().map_err(|e| e.to_string())?,
        )))
        .map_err(|error| error.to_string())?;
    let tracks = wait_stable_tracks(&view.views.catalog.updates, "the import")?;
    println!("[probe] imported {tracks} tracks");

    view.commands
        .dispatch(AppCommand::Devices(DeviceCommand::InviteDevice))
        .map_err(|error| error.to_string())?;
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

/// Open the existing device database `db` (as the desktop app does with
/// `--db`), wait for its active library, and show pairing codes for as long
/// as the probe runs: a new one once a code is used or has expired.
fn invite(db: &Path) -> Result<(), String> {
    if !db.is_file() {
        return Err(format!("no device database at {}", db.display()));
    }
    // Under another machine id, opening the database would make a new
    // device of it and forget its libraries: only the desktop's own id will
    // do, which the probe knows on Linux only.
    if std::fs::read_to_string("/etc/machine-id").is_err() {
        return Err("invite needs /etc/machine-id (Linux), the desktop app's machine id".into());
    }
    let app = open_device(db, "Probe invite")?;
    let view = app_view(&app)?;
    let mut shown = None;
    loop {
        let info = view.views.library_info.updates.borrow().clone();
        match info.invitation_code {
            Some(code) => {
                if shown.as_ref() != Some(&code) {
                    println!("[probe] code {code}");
                    shown = Some(code);
                }
            }
            None => {
                if let Some(message) = &info.devices_message {
                    println!("[probe] {message}");
                }
                view.commands
                    .dispatch(AppCommand::Devices(DeviceCommand::InviteDevice))
                    .map_err(|error| error.to_string())?;
                shown = None;
            }
        }
        std::thread::sleep(Duration::from_secs(1));
    }
}

/// Join with `code`, finish the onboarding at once, and time what follows.
/// With `download`, then download every file and check it.
fn join(dir: &Path, code: &str, download: bool) -> Result<(), String> {
    let started = Instant::now();
    let seconds = || started.elapsed().as_secs_f32();
    let app = open(dir, "Probe join")?;
    let StateView::Onboarding(onboarding) = app.view_state() else {
        return Err(format!(
            "{} already holds a library; use a fresh folder",
            dir.display()
        ));
    };
    let sessions = app.watch_session();
    onboarding
        .commands
        .dispatch(OnboardingCommand::JoinLibrary {
            code: code.to_owned(),
        })
        .map_err(|error| error.to_string())?;
    onboarding
        .commands
        .dispatch(OnboardingCommand::Finish)
        .map_err(|error| error.to_string())?;
    let joining = onboarding.views.joining.updates.clone();
    wait(joining.clone(), Duration::from_secs(60), "pairing", |j| {
        matches!(
            j,
            JoiningViewModel::Syncing { .. } | JoiningViewModel::Synced | JoiningViewModel::Opening
        )
    })?;
    println!("[probe] {:.1}s pairing done", seconds());
    let operations = std::cell::Cell::new(0);
    wait(joining, Duration::from_secs(3600), "the first sync", |j| {
        if let JoiningViewModel::Syncing { to_receive, .. } = j {
            operations.set(operations.get().max(*to_receive));
        }
        *j == JoiningViewModel::Opening
    })?;
    println!(
        "[probe] {:.1}s first sync done (opening): {} operations",
        seconds(),
        operations.get()
    );
    wait(sessions, Duration::from_secs(600), "the app", |session| {
        session.mode == TapeMode::App
    })?;
    println!("[probe] {:.1}s app state entered", seconds());
    let view = app_view(&app)?;
    view.commands
        .dispatch(AppCommand::Catalog(CatalogCommand::Show(
            tape_app::CatalogRequest {
                request: tape_app::RequestType::FullLibrary(tape_app::GroupBy::Track),
                local_only: false,
            },
        )))
        .map_err(|error| error.to_string())?;
    let catalog = wait(
        view.views.catalog.updates.clone(),
        Duration::from_secs(60),
        "the tracks",
        |catalog| matches!(catalog, CatalogViewModel::Tracks(_)),
    )?;
    let tracks = catalog.listing().map_or(0, |listing| listing.total_count);
    println!("[probe] {:.1}s catalog has {tracks} tracks", seconds());

    let cover_count = wait_for_covers(&app, &view.views.library_info.view.database_path)?;
    println!(
        "[probe] {:.1}s all covers present: {cover_count}",
        seconds()
    );
    if !download {
        return Ok(());
    }

    let started = Instant::now();
    view.commands
        .dispatch(AppCommand::Files(FileCommand::Download(
            DownloadScope::Library,
        )))
        .map_err(|error| error.to_string())?;
    let downloads = wait(
        view.views.downloads.updates.clone(),
        Duration::from_secs(600),
        "the downloads",
        |downloads| downloads.done + downloads.failures.len() > 0 && downloads.remaining == 0,
    )?;
    let seconds = started.elapsed().as_secs_f64();
    println!(
        "[probe] downloaded {} files, {} failed, {:.1} MB in {seconds:.1}s ({:.1} MB/s)",
        downloads.done,
        downloads.failures.len(),
        downloads.done_bytes as f64 / 1e6,
        downloads.done_bytes as f64 / 1e6 / seconds.max(0.001)
    );
    if !downloads.failures.is_empty() {
        return Err(format!("downloads failed: {:?}", downloads.failures));
    }

    // Every track plays from a local file whose content hashes to its name.
    view.commands
        .dispatch(AppCommand::Catalog(CatalogCommand::RefreshLibrary))
        .map_err(|error| error.to_string())?;
    let catalog = wait(
        view.views.catalog.updates.clone(),
        Duration::from_secs(10),
        "every track to be local",
        |catalog| {
            rows(catalog)
                .iter()
                .all(|file| matches!(file, FileStatus::Local(_)))
        },
    )?;
    for file in rows(&catalog) {
        let FileStatus::Local(path) = file else {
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

fn tag(dir: &Path, name: &str) -> Result<(), String> {
    let app = open(dir, "Probe host")?;
    let view = app_view(&app)?;
    println!("[probe] reopened");
    view.commands
        .dispatch(AppCommand::Tags(TagCommand::CreateTag {
            name: name.to_owned(),
            with: None,
        }))
        .map_err(|error| error.to_string())?;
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

/// Reopen the library and wait for the tag `name` to arrive.
fn wait_tag(dir: &Path, name: &str) -> Result<(), String> {
    let app = open(dir, "Probe join")?;
    let view = app_view(&app)?;
    println!("[probe] reopened, waiting for the tag {name}");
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

fn open(dir: &Path, name: &str) -> Result<TapeApp, String> {
    std::fs::create_dir_all(dir).map_err(|error| error.to_string())?;
    open_device(&dir.join("device.db"), name)
}

/// The app on the device database `db`, with its files beside it, syncing
/// and finding members as the desktop app does. `name` is used by a device
/// that has none yet.
fn open_device(db: &Path, name: &str) -> Result<TapeApp, String> {
    let machine = std::fs::read_to_string("/etc/machine-id").unwrap_or_else(|_| name.to_owned());
    let mut config = TapeAppConfig::new(machine.trim(), db);
    config.device_name = name.to_owned();
    config.sync = true;
    config.discovery = Some(tape_network::discovery::DiscoveryConfig::default());
    let app = TapeApp::open_with_services(
        config.clone(),
        TapeAppServices {
            library_storage: Arc::new(FolderStorage {
                root: config.files_path,
            }),
            ..TapeAppServices::default()
        },
    )
    .map_err(|error| error.to_string())?;
    wait(
        app.watch_session(),
        Duration::from_secs(60),
        "the app to open",
        |session| session.mode != TapeMode::Loading,
    )?;
    Ok(app)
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

fn rows(catalog: &CatalogViewModel) -> Vec<FileStatus> {
    match catalog {
        CatalogViewModel::Tracks(view) => view
            .window
            .rows
            .iter()
            .map(|row| row.file.clone())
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

/// Count the actual covers referenced by the catalog and wait for the
/// device storage to confirm each download.
fn wait_for_covers(app: &TapeApp, catalog_path: &Path) -> Result<usize, String> {
    let runtime = small_runtime();
    runtime.block_on(async {
        let covers = {
            let catalog = tape_catalog::Catalog::open(catalog_path)
                .await
                .map_err(|error| error.to_string())?;
            catalog.covers().await.map_err(|error| error.to_string())?
        };
        let storage = tape_storage::Storage::open(&app.config().db_path)
            .await
            .map_err(|error| error.to_string())?;
        let mut pending: Vec<_> = covers.iter().map(|cover| cover.blob_id).collect();
        let deadline = Instant::now() + Duration::from_secs(1800);
        while !pending.is_empty() {
            let files = storage
                .get_many(&pending)
                .await
                .map_err(|error| error.to_string())?;
            pending.retain(|blob| {
                !files.get(blob).is_some_and(|file| {
                    file.status == tape_storage::Status::Present && file.path.is_file()
                })
            });
            if pending.is_empty() {
                break;
            }
            if Instant::now() >= deadline {
                return Err(format!("timed out waiting for {} covers", pending.len()));
            }
            tokio::time::sleep(Duration::from_millis(200)).await;
        }
        Ok(covers.len())
    })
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
        let stem = blob_id.to_string();
        let name = match extension {
            Some(extension) => format!("{stem}.{extension}"),
            None => stem.to_owned(),
        };
        self.root.join(kind).join(name)
    }
}

impl LibraryStorageService for FolderStorage {
    fn artwork_thumbnail_specs(&self) -> Vec<ArtworkThumbnailSpec> {
        Vec::new()
    }

    fn audio_path(&self, blob_id: &BlobId, extension: Option<&str>) -> PathBuf {
        self.path("audio", blob_id, extension)
    }

    fn artwork_original_path(&self, blob_id: &BlobId, extension: Option<&str>) -> PathBuf {
        self.path("artwork", blob_id, extension)
    }

    fn artwork_thumbnail_path(&self, blob_id: &BlobId, _spec: ArtworkThumbnailSpec) -> PathBuf {
        self.path("thumbnails", blob_id, None)
    }
}
