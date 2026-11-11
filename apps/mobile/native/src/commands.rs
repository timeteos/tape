use std::collections::HashSet;
use std::future::Future;
use std::sync::Mutex;

use tape_app::{
    AlbumSortAttribute, AppCommand, AppView, CatalogFilter, CatalogGroupSort, CatalogQuery,
    CatalogViewModel, CollectionKind, CommandView, DEFAULT_TRACK_SORT, DownloadScope, SetupCommand,
    StateView, TagsViewModel, TapeApp,
};
use tape_core::TagId;

use crate::dto::{AppStateDto, DownloadPlanDto, RemovalPlanDto, StorageDto};
use crate::observer::{ObserverHandle, SnapshotCallback};
use crate::{MobileBridgeError, MobileBridgeResult};

/// A scope from the UI: its kind (`track`, `file`, `album`, `artist`,
/// `tag`, `library`) and the id of what it names (none for the library).
pub fn parse_scope(kind: &str, id: String) -> MobileBridgeResult<DownloadScope> {
    Ok(match kind {
        "track" => DownloadScope::Track(id.into()),
        "file" => DownloadScope::File(tape_core::BlobId(id)),
        "album" => DownloadScope::Album(id.into()),
        "artist" => DownloadScope::Artist(id.into()),
        "tag" => DownloadScope::Tag(id.into()),
        "library" => DownloadScope::Library,
        other => return Err(MobileBridgeError::new(format!("unknown scope: {other}"))),
    })
}

/// How the storage screen groups what is on this device.
pub fn parse_collection_kind(kind: &str) -> MobileBridgeResult<CollectionKind> {
    Ok(match kind {
        "album" => CollectionKind::Album,
        "artist" => CollectionKind::Artist,
        "tag" => CollectionKind::Tag,
        other => {
            return Err(MobileBridgeError::new(format!(
                "unknown collection: {other}"
            )));
        }
    })
}

/// Waits for one of the app's reads on the calling thread, which is never
/// one of the app's runtime (a native module's background thread).
fn wait<T>(read: impl Future<Output = T>) -> MobileBridgeResult<T> {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .build()
        .map_err(|error| MobileBridgeError::new(format!("cannot wait for a read: {error}")))?;
    Ok(runtime.block_on(read))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MobileLibraryGroupBy {
    Track,
    Album,
    Artist,
}

pub struct MobileBridge {
    shell: TapeApp,
    observer: Mutex<Option<ObserverHandle>>,
}

impl MobileBridge {
    pub fn new(shell: TapeApp) -> Self {
        Self {
            shell,
            observer: Mutex::new(None),
        }
    }

    pub fn request_notification_permission(&self) -> MobileBridgeResult<()> {
        self.dispatch_app(AppCommand::RequestNotificationPermission)
    }
    pub fn refresh_notification_permission(&self) -> MobileBridgeResult<()> {
        self.dispatch_app(AppCommand::RefreshNotificationPermission)
    }
    pub fn set_notification_preferences(
        &self,
        download_errors: Option<bool>,
        now_playing: Option<bool>,
    ) -> MobileBridgeResult<()> {
        self.dispatch_app(AppCommand::SetNotificationPreferences {
            download_errors,
            now_playing,
        })
    }

    pub fn snapshot(&self) -> MobileBridgeResult<AppStateDto> {
        AppStateDto::try_from(self.shell.view_state())
    }

    pub fn set_library_group_by(&self, group_by: MobileLibraryGroupBy) -> MobileBridgeResult<()> {
        let app = self.app_command_view()?;
        let filter = tag_filter(&app.views.tags.view);
        let group_and_sort_by = match group_by {
            MobileLibraryGroupBy::Track => CatalogGroupSort::Track(current_track_sort(&app.views)),
            MobileLibraryGroupBy::Album => CatalogGroupSort::Album(current_album_sort(&app.views)),
            MobileLibraryGroupBy::Artist => CatalogGroupSort::Artist,
        };

        self.dispatch_app(AppCommand::SetCatalogQuery(CatalogQuery {
            group_and_sort_by,
            filter,
            requested_range: 0..200,
        }))
    }

    pub fn set_library_track_visible_range(&self, start: u32, end: u32) -> MobileBridgeResult<()> {
        let app = self.app_command_view()?;
        self.dispatch_app(AppCommand::SetCatalogQuery(CatalogQuery {
            group_and_sort_by: catalog_group(&app.views),
            filter: tag_filter(&app.views.tags.view),
            requested_range: start as usize..end as usize,
        }))
    }

    pub fn set_selected_tags(&self, tag_ids: Option<Vec<String>>) -> MobileBridgeResult<()> {
        let tag_ids = tag_ids.map(|ids| ids.into_iter().map(TagId::from).collect());
        self.dispatch_app(AppCommand::SetTagFilter { tag_ids })
    }

    /// Search the library: the answer comes back in the snapshot's `search`,
    /// with the text it answers (the desktop palette's command).
    pub fn search(&self, text: impl Into<String>) -> MobileBridgeResult<()> {
        self.dispatch_app(AppCommand::SearchPalette(text.into()))
    }

    /// Show an album's page in the catalog, as the desktop does from search.
    /// The tag selection is kept for when the library listing comes back.
    pub fn show_album(&self, album_id: impl Into<String>) -> MobileBridgeResult<()> {
        let app = self.app_command_view()?;
        self.dispatch_app(AppCommand::SetCatalogQuery(CatalogQuery {
            group_and_sort_by: catalog_group(&app.views),
            filter: CatalogFilter::Album(album_id.into().into()),
            // Detail pages render the complete collection, rather than a listing window.
            requested_range: 0..usize::MAX,
        }))
    }

    /// Show an artist's page in the catalog, as the desktop does from search.
    pub fn show_artist(&self, artist_id: impl Into<String>) -> MobileBridgeResult<()> {
        self.dispatch_app(AppCommand::SetCatalogQuery(CatalogQuery {
            group_and_sort_by: CatalogGroupSort::Artist,
            filter: CatalogFilter::Artist(artist_id.into().into()),
            // Detail pages render the complete collection, rather than a listing window.
            requested_range: 0..usize::MAX,
        }))
    }

    /// Setup: create a new library on this device.
    pub fn create_library(&self, name: impl Into<String>) -> MobileBridgeResult<()> {
        self.dispatch_setup(SetupCommand::CreateLibrary { name: name.into() })
    }

    /// Setup: join a library shown on another device, with its code.
    pub fn join_library(&self, code: impl Into<String>) -> MobileBridgeResult<()> {
        self.dispatch_setup(SetupCommand::JoinLibrary { code: code.into() })
    }

    /// Show a pairing code (in the library info) to add a device.
    pub fn invite_device(&self) -> MobileBridgeResult<()> {
        self.dispatch_app(AppCommand::InviteDevice)
    }

    pub fn cancel_invitation(&self) -> MobileBridgeResult<()> {
        self.dispatch_app(AppCommand::CancelInvitation)
    }

    pub fn remove_device(&self, device_id: impl Into<String>) -> MobileBridgeResult<()> {
        self.dispatch_app(AppCommand::RemoveDevice {
            device_id: device_id.into(),
        })
    }

    pub fn play_track(&self, track_id: impl Into<String>) -> MobileBridgeResult<()> {
        self.dispatch_app(AppCommand::PlayTrack(track_id.into().into()))
    }

    pub fn activate_track_from_view(
        &self,
        track_id: impl Into<String>,
        shuffling: bool,
    ) -> MobileBridgeResult<()> {
        let track = track_id.into().into();
        self.dispatch_app(if shuffling {
            AppCommand::PlayTrackShuffled(track)
        } else {
            AppCommand::PlayTrack(track)
        })
    }

    /// Download what the scope lacks; refused when it does not fit (the UI
    /// asks `plan_download` first, to say so).
    pub fn download(&self, scope: DownloadScope) -> MobileBridgeResult<()> {
        self.dispatch_app(AppCommand::Download(scope))
    }

    pub fn cancel_downloads(&self, scope: DownloadScope) -> MobileBridgeResult<()> {
        self.dispatch_app(AppCommand::CancelDownloads(scope))
    }

    pub fn cancel_all_downloads(&self) -> MobileBridgeResult<()> {
        self.dispatch_app(AppCommand::CancelAllDownloads)
    }

    /// The user saw the failures (the downloads' overview closed).
    pub fn clear_download_failures(&self) -> MobileBridgeResult<()> {
        self.dispatch_app(AppCommand::ClearDownloadFailures)
    }

    /// Delete the scope's audio files from this device; the outcome is the
    /// downloads' message, or the status' last error.
    pub fn delete_files(&self, scope: DownloadScope) -> MobileBridgeResult<()> {
        self.dispatch_app(AppCommand::DeleteFiles(scope))
    }

    pub fn plan_download(&self, scope: DownloadScope) -> MobileBridgeResult<DownloadPlanDto> {
        Ok(wait(self.shell.plan_download(scope))??.into())
    }

    pub fn plan_removal(&self, scope: DownloadScope) -> MobileBridgeResult<RemovalPlanDto> {
        Ok(wait(self.shell.plan_removal(scope))??.into())
    }

    pub fn storage(&self, kind: CollectionKind) -> MobileBridgeResult<StorageDto> {
        Ok(wait(self.shell.storage(kind))??.into())
    }

    pub fn next_track(&self) -> MobileBridgeResult<()> {
        self.dispatch_app(AppCommand::Skip)
    }
    pub fn previous_track(&self) -> MobileBridgeResult<()> {
        self.dispatch_app(AppCommand::Previous)
    }

    pub fn toggle_playback(&self) -> MobileBridgeResult<()> {
        self.dispatch_app(AppCommand::TogglePlayback)
    }

    pub fn seek_playback(&self, position_ms: u64) -> MobileBridgeResult<()> {
        self.dispatch_app(AppCommand::Seek(position_ms))
    }

    /// Push the state to `callback` as it changes (see `crate::observer`):
    /// the whole state first.
    pub fn start_observing(&self, callback: SnapshotCallback) {
        self.stop_observing();
        let handle = crate::observer::start(self.shell.clone(), callback);
        *self.observer.lock().unwrap_or_else(|e| e.into_inner()) = Some(handle);
    }

    pub fn stop_observing(&self) {
        let mut slot = self.observer.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(handle) = slot.take() {
            handle.stop();
        }
    }

    fn dispatch_app(&self, command: AppCommand) -> MobileBridgeResult<()> {
        self.app_command_view()?.commands.dispatch(command)?;
        Ok(())
    }

    fn dispatch_setup(&self, command: SetupCommand) -> MobileBridgeResult<()> {
        match self.shell.view_state() {
            StateView::Setup(setup) => {
                setup.commands.dispatch(command)?;
                Ok(())
            }
            _ => Err(crate::MobileBridgeError::new(
                "setup commands are not available in the active mode",
            )),
        }
    }

    fn app_command_view(&self) -> MobileBridgeResult<CommandView<AppCommand, AppView>> {
        match self.shell.view_state() {
            StateView::App(app) => Ok(app),
            _ => Err(crate::MobileBridgeError::new(
                "app commands are not available in the active mode",
            )),
        }
    }
}

fn catalog_group(app: &AppView) -> CatalogGroupSort {
    match &app.catalog.view {
        CatalogViewModel::Tracks(view) => CatalogGroupSort::Track(view.sort),
        CatalogViewModel::Albums(view) => CatalogGroupSort::Album(view.sort),
        CatalogViewModel::Album(_) => CatalogGroupSort::Album(default_album_sort()),
        CatalogViewModel::Artists(_) | CatalogViewModel::Artist(_) => CatalogGroupSort::Artist,
    }
}

fn current_track_sort(app: &AppView) -> tape_app::TrackSortSpec {
    match &app.catalog.view {
        CatalogViewModel::Tracks(view) => view.sort,
        _ => DEFAULT_TRACK_SORT,
    }
}

fn current_album_sort(app: &AppView) -> [AlbumSortAttribute; 2] {
    match &app.catalog.view {
        CatalogViewModel::Albums(view) => view.sort,
        _ => default_album_sort(),
    }
}

fn default_album_sort() -> [AlbumSortAttribute; 2] {
    [Default::default(), Default::default()]
}

fn tag_filter(tags: &TagsViewModel) -> CatalogFilter {
    CatalogFilter::Tags(
        tags.selected_tags
            .as_ref()
            .map(|tags| tags.iter().cloned().collect::<HashSet<_>>()),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;
    use std::time::{Duration, Instant};

    #[test]
    fn joining_with_an_invalid_code_exposes_the_app_error_in_the_setup_snapshot() {
        let dir = tempfile::tempdir().unwrap();
        let shell = TapeApp::open(tape_app::TapeAppConfig::new(
            "bridge-test",
            dir.path().join("app.db"),
        ))
        .unwrap();
        let bridge = MobileBridge::new(shell);
        bridge.join_library("bogus").unwrap();
        let deadline = Instant::now() + Duration::from_secs(3);
        loop {
            let snapshot = bridge.snapshot().unwrap();
            let AppStateDto::Setup(setup) = &snapshot else {
                panic!("join failure left setup");
            };
            if let Some(error) = &setup.status.last_error {
                assert!(!error.is_empty());
                let json = serde_json::to_value(&snapshot).unwrap();
                assert_eq!(json["app"]["status"]["lastError"], *error);
                assert!(json["app"].get("replication").is_none());
                break;
            }
            assert!(
                Instant::now() < deadline,
                "join error never reached snapshot"
            );
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(bridge.download(DownloadScope::Track("1:1".into())).is_err());
        assert!(bridge.download(DownloadScope::Library).is_err());
        assert!(bridge.plan_download(DownloadScope::Library).is_err());
        assert!(bridge.storage(CollectionKind::Album).is_err());
        assert!(bridge.play_track("1:1").is_err());
        assert!(bridge.next_track().is_err());
        assert!(bridge.previous_track().is_err());
        assert!(bridge.search("x").is_err());
    }

    fn wait_for_snapshot(
        bridge: &MobileBridge,
        what: &str,
        done: impl Fn(&AppStateDto) -> bool,
    ) -> AppStateDto {
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            let snapshot = bridge.snapshot().unwrap();
            if done(&snapshot) {
                return snapshot;
            }
            assert!(Instant::now() < deadline, "{what} never reached snapshot");
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    struct LargeArtistImporter;

    impl tape_app::Importer for LargeArtistImporter {
        fn list(
            &self,
            root: &std::path::Path,
        ) -> Result<Vec<tape_app::Source>, tape_app::ImportError> {
            Ok((0..202)
                .map(|index| tape_app::Source {
                    path: root.join(index.to_string()),
                    size: 1,
                    modified: std::time::SystemTime::UNIX_EPOCH,
                    folder_cover: None,
                })
                .collect())
        }

        fn prepare(
            &self,
            source: &tape_app::Source,
            scratch: &std::path::Path,
        ) -> Result<tape_app::Prepared, tape_app::ImportError> {
            let index: u32 = source
                .path
                .file_name()
                .unwrap()
                .to_str()
                .unwrap()
                .parse()
                .unwrap();
            let mut bytes = [0; 32];
            bytes[..4].copy_from_slice(&index.to_le_bytes());
            let blob = tape_core::ops::BlobId(bytes);
            let path = scratch.join(index.to_string());
            std::fs::write(&path, [0]).unwrap();
            Ok(tape_app::Prepared {
                track: tape_core::ops::NewTrack {
                    blob,
                    size: 1,
                    duration_seconds: Some(1),
                    title: format!("Track {index:03}"),
                    artist: "Large Artist".into(),
                    album: (index < 201).then(|| "Large Album".into()),
                    album_artist: None,
                    track_number: Some(index + 1),
                    disc_number: None,
                    year: None,
                },
                audio: tape_app::PreparedFile {
                    path,
                    blob,
                    size: 1,
                    extension: "wav",
                },
                cover: None,
            })
        }
    }

    #[test]
    fn search_detail_pages_include_tracks_beyond_the_first_200() {
        let dir = tempfile::tempdir().unwrap();
        let mut config =
            tape_app::TapeAppConfig::new("large-artist-test", dir.path().join("app.db"));
        config.files_path = dir.path().join("files");
        let bridge = MobileBridge::new(
            TapeApp::open_with_services(
                config,
                tape_app::TapeAppServices {
                    importer: Some(Arc::new(LargeArtistImporter)),
                    library_storage: Arc::new(crate::MobileLibraryStorageService::new(
                        dir.path().join("files"),
                        dir.path().join("artwork"),
                    )),
                    ..Default::default()
                },
            )
            .unwrap(),
        );
        bridge.create_library("Test").unwrap();
        wait_for_snapshot(&bridge, "library", |s| matches!(s, AppStateDto::Home(_)));
        bridge
            .dispatch_app(AppCommand::ImportPath(dir.path().join("source")))
            .unwrap();
        let deadline = Instant::now() + Duration::from_secs(30);
        loop {
            let app = bridge.app_command_view().unwrap();
            if app
                .views
                .status
                .view
                .import
                .as_ref()
                .is_some_and(|i| i.phase == tape_app::ImportProgressPhase::Finished)
            {
                break;
            }
            assert!(Instant::now() < deadline, "import did not finish");
            std::thread::sleep(Duration::from_millis(10));
        }
        bridge.search("Large").unwrap();
        let result = wait_for_snapshot(
            &bridge,
            "search",
            |s| matches!(s, AppStateDto::Home(a) if a.search.query == "Large"),
        );
        let AppStateDto::Home(app) = result else {
            unreachable!()
        };
        bridge.show_album(app.search.albums[0].id.clone()).unwrap();
        wait_for_snapshot(&bridge, "complete album", |s| {
            matches!(s, AppStateDto::Home(a)
            if matches!(&a.library.data, crate::dto::LibraryDataDto::AlbumDetail(d) if d.tracks.len() == 201))
        });
        bridge
            .show_artist(app.search.artists[0].id.clone())
            .unwrap();
        wait_for_snapshot(&bridge, "album-less track beyond first 200", |s| {
            matches!(s, AppStateDto::Home(a)
            if matches!(&a.library.data, crate::dto::LibraryDataDto::ArtistDetail(d)
                if d.sections.albums.iter().flat_map(|album| &album.tracks)
                    .chain(&d.sections.loose_tracks).any(|track| track.title == "Track 201")
                    && d.sections.albums.iter().map(|album| album.tracks.len()).sum::<usize>() + d.sections.loose_tracks.len() == 202))
        });
    }

    #[test]
    fn the_observer_pushes_the_state_then_only_what_changed() {
        let dir = tempfile::tempdir().unwrap();
        let mut config = tape_app::TapeAppConfig::new("bridge-test", dir.path().join("app.db"));
        config.files_path = dir.path().join("files");
        let bridge = crate::open_android_app_shell(config, dir.path().join("cache")).unwrap();
        bridge.create_library("Test").unwrap();
        wait_for_snapshot(&bridge, "the library", |snapshot| {
            matches!(snapshot, AppStateDto::Home(_))
        });

        let messages = Arc::new(Mutex::new(Vec::<serde_json::Value>::new()));
        let pushed = Arc::clone(&messages);
        bridge.start_observing(Arc::new(move |json: String| {
            pushed
                .lock()
                .unwrap()
                .push(serde_json::from_str(&json).unwrap());
        }));
        let received = |what: &str, found: &dyn Fn(&serde_json::Value) -> bool| {
            let deadline = Instant::now() + Duration::from_secs(5);
            loop {
                if let Some(message) = messages.lock().unwrap().iter().find(|m| found(m)) {
                    return message.clone();
                }
                assert!(Instant::now() < deadline, "{what} was never pushed");
                std::thread::sleep(Duration::from_millis(10));
            }
        };
        // The whole state first, the downloads included.
        let full = received("the state", &|m| m["state"] == "home");
        assert_eq!(full["app"]["downloads"]["active"], false);

        bridge.search("nothing here").unwrap();
        let patch = received("the answer", &|m| {
            m["patch"]["search"]["query"] == "nothing here"
        });
        let fields: Vec<&String> = patch["patch"].as_object().unwrap().keys().collect();
        assert_eq!(fields, ["search"]);
        assert!(
            patch["patch"]["search"]["tracks"]
                .as_array()
                .unwrap()
                .is_empty()
        );
        bridge.stop_observing();
    }

    #[test]
    fn scopes_and_storage_kinds_come_from_the_ui_by_name() {
        assert_eq!(
            parse_scope("album", "a".into()).unwrap(),
            DownloadScope::Album("a".into())
        );
        assert_eq!(
            parse_scope("file", "b".into()).unwrap(),
            DownloadScope::File(tape_core::BlobId("b".into()))
        );
        assert_eq!(
            parse_scope("library", String::new()).unwrap(),
            DownloadScope::Library
        );
        assert!(parse_scope("disk", String::new()).is_err());
        assert_eq!(parse_collection_kind("tag").unwrap(), CollectionKind::Tag);
        assert!(parse_collection_kind("track").is_err());
    }
}
