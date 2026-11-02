use std::time::Duration;

use tempfile::TempDir;
use tokio::sync::watch;

use std::path::{Path, PathBuf};
use std::sync::Arc;

use tape_core::BlobId;

use crate::{
    AppResult, ArtworkThumbnailSpec, LibraryStorageFuture, LibraryStorageService, SetupCommand,
    StateView, StatusViewModel, TapeApp, TapeAppConfig, TapeAppServices, TapeMode,
};

pub(crate) fn open_test_app() -> (TempDir, TapeApp) {
    let dir = tempfile::tempdir().unwrap();
    let app = TapeApp::open(TapeAppConfig::new(
        "test-device",
        dir.path().join("tape.db"),
    ))
    .unwrap();
    (dir, app)
}

/// Block the test thread until `receiver` holds a value matching `predicate`.
pub(crate) fn wait_for<T: Clone>(
    mut receiver: watch::Receiver<T>,
    predicate: impl FnMut(&T) -> bool,
) -> T {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_time()
        .build()
        .unwrap();
    runtime.block_on(async move {
        tokio::time::timeout(Duration::from_secs(10), receiver.wait_for(predicate))
            .await
            .expect("timed out waiting for view update")
            .expect("view channel closed")
            .clone()
    })
}

#[test]
fn dispatch_enqueues_and_controller_reports_errors_in_status() {
    let (_dir, app) = open_test_app();
    let StateView::Setup(setup) = app.view_state() else {
        panic!("a fresh app should start in setup mode");
    };

    // The caller only enqueues; the failure is not returned here...
    setup
        .commands
        .dispatch(SetupCommand::CreateLibrary {
            name: "   ".to_owned(),
        })
        .unwrap();

    // ...but is published by the controller task into the mode's status.
    let status = wait_for(setup.views.status.updates, |status: &StatusViewModel| {
        status.last_error.is_some()
    });
    assert_eq!(
        status.last_error.as_deref(),
        Some("library name cannot be empty")
    );
}

#[test]
fn state_transitions_are_observable_from_another_thread() {
    let (_dir, app) = open_test_app();
    let sessions = app.watch_session();
    let initial = app.session();
    assert_eq!(initial.mode, TapeMode::Setup);

    // A transition made by background work (here: another thread) must wake
    // subscribers without anything else having to happen in the UI.
    let background = app.clone();
    std::thread::spawn(move || background.enter_setup())
        .join()
        .unwrap();

    let next = wait_for(sessions, |session| session.generation > initial.generation);
    // Same mode, new session: a frontend must still rebuild its subscriptions.
    assert_eq!(next.mode, TapeMode::Setup);
    assert!(matches!(app.view_state(), StateView::Setup(_)));
}

#[test]
fn commands_from_a_previous_session_are_rejected_even_in_the_same_mode() {
    let (_dir, app) = open_test_app();
    let StateView::Setup(old) = app.view_state() else {
        panic!("a fresh app should start in setup mode");
    };

    app.enter_setup();

    let error = old
        .commands
        .dispatch(SetupCommand::CreateLibrary {
            name: "   ".to_owned(),
        })
        .unwrap_err();
    assert!(
        error.message.contains("no longer valid"),
        "{}",
        error.message
    );

    let StateView::Setup(current) = app.view_state() else {
        panic!("expected setup mode");
    };
    current
        .commands
        .dispatch(SetupCommand::CreateLibrary {
            name: "   ".to_owned(),
        })
        .unwrap();
}

/// Library storage rooted in a temporary directory.
struct TempLibraryStorage {
    root: PathBuf,
}

impl TempLibraryStorage {
    fn path(&self, kind: &str, blob_id: &BlobId) -> PathBuf {
        self.root.join(kind).join(blob_id.0.replace(':', "_"))
    }
}

impl LibraryStorageService for TempLibraryStorage {
    fn ensure_roots<'a>(&'a self) -> LibraryStorageFuture<'a, AppResult<()>> {
        Box::pin(async move {
            std::fs::create_dir_all(&self.root)
                .map_err(|error| crate::AppError::new(error.to_string()))
        })
    }

    fn artwork_thumbnail_specs(&self) -> Vec<ArtworkThumbnailSpec> {
        Vec::new()
    }

    fn audio_path(&self, blob_id: &BlobId, _file_extension: Option<&str>) -> PathBuf {
        self.path("audio", blob_id)
    }

    fn audio_uri(&self, blob_id: &BlobId, file_extension: Option<&str>) -> String {
        self.audio_path(blob_id, file_extension)
            .display()
            .to_string()
    }

    fn artwork_original_path(&self, blob_id: &BlobId, _file_extension: Option<&str>) -> PathBuf {
        self.path("artwork", blob_id)
    }

    fn artwork_original_uri(&self, blob_id: &BlobId, file_extension: Option<&str>) -> String {
        self.artwork_original_path(blob_id, file_extension)
            .display()
            .to_string()
    }

    fn artwork_thumbnail_path(&self, blob_id: &BlobId, _spec: ArtworkThumbnailSpec) -> PathBuf {
        self.path("thumbs", blob_id)
    }

    fn artwork_thumbnail_uri(&self, blob_id: &BlobId, spec: ArtworkThumbnailSpec) -> String {
        self.artwork_thumbnail_path(blob_id, spec)
            .display()
            .to_string()
    }
}

fn open_with_storage(dir: &Path) -> TapeApp {
    TapeApp::open_with_services(
        TapeAppConfig::new("test-device", dir.join("tape.db")),
        TapeAppServices {
            library_storage: Arc::new(TempLibraryStorage {
                root: dir.join("files"),
            }),
            ..TapeAppServices::default()
        },
    )
    .unwrap()
}

#[test]
fn created_library_and_reopened_library_enter_the_app_the_same_way() {
    let dir = tempfile::tempdir().unwrap();

    let app = open_with_storage(dir.path());
    let sessions = app.watch_session();
    let StateView::Setup(setup) = app.view_state() else {
        panic!("a fresh app should start in setup mode");
    };
    setup
        .commands
        .dispatch(SetupCommand::CreateLibrary {
            name: "Test library".to_owned(),
        })
        .unwrap();
    wait_for(sessions, |session| session.mode == TapeMode::App);
    let StateView::App(created) = app.view_state() else {
        panic!("creating a library should enter the app");
    };
    drop(app);

    // Startup with an active library goes through the same entry path.
    let reopened = open_with_storage(dir.path());
    assert_eq!(reopened.mode(), TapeMode::App);
    let StateView::App(reopened_view) = reopened.view_state() else {
        panic!("reopening should enter the app directly");
    };
    assert_eq!(
        reopened_view.views.library_info.view,
        created.views.library_info.view
    );
    assert_eq!(reopened_view.views.catalog.view, created.views.catalog.view);
    assert_eq!(reopened_view.views.tags.view, created.views.tags.view);
}

/// `testdata/` (not committed) next to the workspace root, if present.
fn testdata(name: &str) -> Option<PathBuf> {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .ancestors()
        .map(|dir| dir.join("testdata").join(name))
        .find(|path| path.exists())
}

fn track_rows(catalog: &crate::CatalogViewModel) -> Vec<crate::TrackRowViewModel> {
    match catalog {
        crate::CatalogViewModel::Tracks(view) => view.rows.clone(),
        _ => Vec::new(),
    }
}

/// Import, tag, re-import and reopen through the app, on the real catalog.
#[test]
fn imported_tracks_can_be_tagged_and_survive_a_reopen() {
    let Some(album) = testdata("full_albums") else {
        eprintln!("skipped: testdata/full_albums is not present");
        return;
    };
    let dir = tempfile::tempdir().unwrap();
    let app = open_with_storage(dir.path());
    let sessions = app.watch_session();
    let StateView::Setup(setup) = app.view_state() else {
        panic!("a fresh app should start in setup mode");
    };
    setup
        .commands
        .dispatch(SetupCommand::CreateLibrary {
            name: "Test library".to_owned(),
        })
        .unwrap();
    wait_for(sessions, |session| session.mode == TapeMode::App);
    let StateView::App(view) = app.view_state() else {
        panic!("creating a library should enter the app");
    };

    view.commands
        .dispatch(crate::AppCommand::ImportPath(album.clone()))
        .unwrap();
    let catalog = wait_for(view.views.catalog.updates.clone(), |catalog| {
        !track_rows(catalog).is_empty()
    });
    let rows = track_rows(&catalog);
    let imported = rows.len();
    assert!(imported >= 2, "the albums have several tracks");

    let first = rows[0].id.clone();
    view.commands
        .dispatch(crate::AppCommand::CreateTag {
            name: "favourite".to_owned(),
            track_id: Some(first.clone()),
        })
        .unwrap();
    let catalog = wait_for(view.views.catalog.updates.clone(), |catalog| {
        track_rows(catalog)
            .iter()
            .any(|row| row.id == first && !row.tag_ids.is_empty())
    });
    let tags = view.views.tags.updates.borrow().clone();
    assert_eq!(tags.tags.len(), 1);
    assert_eq!(tags.tags[0].name, "favourite");

    // The same files again: nothing new.
    view.commands
        .dispatch(crate::AppCommand::ImportPath(album))
        .unwrap();
    view.commands
        .dispatch(crate::AppCommand::RefreshLibrary)
        .unwrap();
    std::thread::sleep(Duration::from_millis(500));
    assert_eq!(
        track_rows(&view.views.catalog.updates.borrow()).len(),
        imported
    );
    drop(view);
    drop(app);

    let reopened = open_with_storage(dir.path());
    let StateView::App(again) = reopened.view_state() else {
        panic!("reopening should enter the app directly");
    };
    let reopened_rows = track_rows(&again.views.catalog.view);
    assert_eq!(reopened_rows.len(), imported);
    assert_eq!(reopened_rows, track_rows(&catalog));
}
