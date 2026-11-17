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
    wait_for_setup(&bridge);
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
    assert!(bridge.play_view(false).is_err());
    assert!(bridge.play_view(true).is_err());
    assert!(bridge.next_track().is_err());
    assert!(bridge.previous_track().is_err());
    assert!(bridge.search("x").is_err());
}

/// The app opens in `Loading`, then shows setup.
fn wait_for_setup(bridge: &MobileBridge) {
    wait_for_snapshot(bridge, "setup", |s| matches!(s, AppStateDto::Setup(_)));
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
    fn export(
        &self,
        _: &std::path::Path,
        _: Vec<tape_app::ExportTrack>,
        _: Vec<tape_app::ExportPlaylist>,
        _: &dyn Fn(tape_app::ExportProgress),
    ) -> Result<tape_app::ExportReport, tape_app::ImportError> {
        unreachable!("This import-only test never exports")
    }

    fn scan(&self, root: &std::path::Path) -> Result<tape_app::ImportPlan, tape_app::ImportError> {
        Ok(tape_app::ImportPlan {
            sources: (0..202)
                .map(|index| tape_app::Source {
                    path: root.join(index.to_string()),
                    size: 1,
                    modified: std::time::SystemTime::UNIX_EPOCH,
                    folder_cover: None,
                })
                .collect(),
            ..Default::default()
        })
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
                artist_sort_name: None,
                album_artist_sort_name: None,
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
    let mut config = tape_app::TapeAppConfig::new("large-artist-test", dir.path().join("app.db"));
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
    wait_for_setup(&bridge);
    bridge.create_library("Test").unwrap();
    wait_for_snapshot(&bridge, "library", |s| matches!(s, AppStateDto::Home(_)));
    bridge
        .dispatch_app(AppCommand::Imports(tape_app::ImportCommand::ImportPath(
            dir.path().join("source"),
        )))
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
    wait_for_setup(&bridge);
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
    let file = tape_core::BlobId([7; 32]);
    assert_eq!(
        parse_scope("file", file.to_text()).unwrap(),
        DownloadScope::File(file)
    );
    assert!(parse_scope("file", "b".into()).is_err());
    assert_eq!(
        parse_scope("library", String::new()).unwrap(),
        DownloadScope::Library
    );
    assert!(parse_scope("disk", String::new()).is_err());
    assert_eq!(parse_collection_kind("tag").unwrap(), CollectionKind::Tag);
    assert!(parse_collection_kind("track").is_err());
}

#[test]
fn selected_tags_downloads_keep_the_whole_selection() {
    assert_eq!(
        parse_scope("tags", r#"["a","b"]"#.into()).unwrap(),
        DownloadScope::Tags(vec!["a".into(), "b".into()])
    );
    assert!(parse_scope("tags", "a,b".into()).is_err());
}

#[test]
fn a_chosen_sort_attribute_has_its_order() {
    assert_eq!(
        parse_track_sort("year", SortOrder::Down).unwrap(),
        SortBy {
            key: TrackSortKey::Year,
            order: SortOrder::Down
        }
    );
    assert_eq!(
        parse_album_sort("artist", SortOrder::Up).unwrap(),
        SortBy {
            key: AlbumSortKey::Artist,
            order: SortOrder::Up
        }
    );
    assert!(parse_track_sort("name", SortOrder::Up).is_err());
}
