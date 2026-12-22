use super::*;
use crate::dto::LibraryGroupByDto;
use std::sync::Arc;
use std::time::{Duration, Instant};

#[test]
fn joining_with_an_invalid_code_exposes_the_app_error_in_the_onboarding_snapshot() {
    let dir = tempfile::tempdir().unwrap();
    let shell = TapeApp::open(tape_app::TapeAppConfig::new(
        "bridge-test",
        dir.path().join("app.db"),
    ))
    .unwrap();
    let bridge = MobileBridge::new(shell);
    wait_for_onboarding(&bridge);
    bridge.join_library("AAAA-AAAA-AAAA").unwrap();
    let deadline = Instant::now() + Duration::from_secs(3);
    loop {
        let snapshot = bridge.snapshot().unwrap();
        let AppStateDto::Onboarding(onboarding) = &snapshot else {
            panic!("join failure left onboarding");
        };
        if let Some(notice) = &onboarding.error {
            assert_eq!(notice.title, "Wrong pairing code");
            assert!(!notice.detail.is_empty());
            assert!(notice.wrong_code);
            let json = serde_json::to_value(&snapshot).unwrap();
            assert!(json["app"].get("status").is_none());
            assert_eq!(json["app"]["error"]["title"], "Wrong pairing code");
            assert_eq!(json["app"]["error"]["wrongCode"], true);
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
    assert!(bridge.listening_stats(StatsRangeDto::Week).is_err());
    assert!(bridge.play_track("1:1").is_err());
    assert!(
        bridge
            .dispatch_playback(PlaybackBridgeCommand::PlayView {
                version: CatalogVersion::default(),
                random: false,
            })
            .is_err()
    );
    assert!(
        bridge
            .dispatch_playback(PlaybackBridgeCommand::PlayView {
                version: CatalogVersion::default(),
                random: true,
            })
            .is_err()
    );
    assert!(
        bridge
            .dispatch_library(LibraryCommand::ShowStack {
                stack: StackDto::Home
            })
            .is_err()
    );
    assert!(
        bridge
            .dispatch_library(LibraryCommand::ShareReceive {
                code: "AAAA-AAAA-AAAA".into()
            })
            .is_err()
    );
    assert!(bridge.next_track().is_err());
    assert!(bridge.previous_track().is_err());
    assert!(bridge.search("x").is_err());
}

/// The app opens in `Loading`, then shows onboarding.
fn wait_for_onboarding(bridge: &MobileBridge) {
    wait_for_snapshot(bridge, "onboarding", |s| {
        matches!(s, AppStateDto::Onboarding(_))
    });
}

fn create_fixture_library(bridge: &MobileBridge, name: &str) {
    bridge.create_library(name).unwrap();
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

#[test]
fn leaving_a_library_pushes_the_setup_snapshot() {
    let dir = tempfile::tempdir().unwrap();
    let mut config = tape_app::TapeAppConfig::new("bridge-test", dir.path().join("app.db"));
    config.files_path = dir.path().join("files");
    let bridge = crate::open_android_app_shell(config, dir.path().join("cache"), None).unwrap();
    wait_for_onboarding(&bridge);
    let (send, receive) = std::sync::mpsc::channel();
    bridge.start_observing(Arc::new(move |json| {
        let _ = send.send(serde_json::from_str::<serde_json::Value>(&json).unwrap());
    }));
    let receive_snapshot = |what: &str, done: &dyn Fn(&serde_json::Value) -> bool| {
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            let message = receive
                .recv_timeout(deadline.saturating_duration_since(Instant::now()))
                .unwrap_or_else(|error| panic!("{what} was never pushed: {error}"));
            if done(&message) {
                break message;
            }
        }
    };
    let setup = receive_snapshot("initial setup", &|m| m["state"] == "setup");
    assert_eq!(setup["app"]["activity"]["kind"], "idle");
    assert!(bridge.leave_library().is_err());

    bridge.create_library("  ").unwrap();
    let refused = receive_snapshot("refused name", &|m| !m["app"]["error"].is_null());
    assert_eq!(refused["state"], "setup");

    create_fixture_library(&bridge, "Test");
    let home = receive_snapshot("open library", &|m| m["state"] == "home");
    let info = &home["app"]["libraryInfo"];
    assert_eq!(info["libraryName"], "Test");
    assert_eq!(info["deviceName"], setup["app"]["deviceName"]);
    assert_eq!(info["devices"].as_array().unwrap().len(), 1);
    assert_eq!(info["devices"][0]["id"], info["deviceId"]);
    assert_eq!(info["devices"][0]["thisDevice"], true);
    assert!(home["app"]["status"]["lastError"].is_null());

    bridge.leave_library().unwrap();
    let after_leave = receive_snapshot("setup after leaving", &|m| m["state"] == "setup");
    assert_eq!(after_leave["app"], setup["app"]);

    bridge.stop_observing();
}

struct TestImporter(u32);

const TEST_AUDIO: &[u8] =
    include_bytes!("../../../../../crates/media/import-export/tests/fixtures/sine.wav");

impl tape_app::Importer for TestImporter {
    fn export(
        &self,
        _: &std::path::Path,
        _: Vec<tape_app::ExportTrack>,
        _: Vec<tape_app::ExportPlaylist>,
        _: Vec<tape_app::ExportArtist>,
        _: tape_app::ExportLayout,
        _: &dyn Fn(tape_app::ExportProgress),
    ) -> Result<tape_app::ExportReport, tape_app::ImportError> {
        unreachable!("This import-only test never exports")
    }

    fn export_track(
        &self,
        _: &std::path::Path,
        _: &std::path::Path,
        _: &str,
        _: &tape_core::import::ExportTags,
    ) -> Result<std::path::PathBuf, tape_app::ImportError> {
        unreachable!("This import-only test never exports")
    }

    fn scan(
        &self,
        roots: &[std::path::PathBuf],
    ) -> Result<tape_app::ImportPlan, tape_app::ImportError> {
        let root = roots
            .first()
            .map(std::path::PathBuf::as_path)
            .unwrap_or(std::path::Path::new("."));
        Ok(tape_app::ImportPlan {
            sources: (0..self.0)
                .map(|index| tape_app::Source {
                    path: root.join(index.to_string()),
                    size: TEST_AUDIO.len() as u64,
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
        std::fs::write(&path, TEST_AUDIO).unwrap();
        Ok(tape_app::Prepared {
            track: tape_core::ops::NewTrack {
                blob,
                size: source.size,
                duration_seconds: 1,
                title: format!("Track {index:03}"),
                artists: tape_core::TrackArtists::one("Large Artist"),
                album: (index < 201).then(|| "Large Album".into()),
                album_artist: None,
                album_artist_sort_name: None,
                track_number: Some(index + 1),
                disc_number: None,
                year: None,
                lyrics: None,
                timed_lyrics: None,
                cover: None,
                loudness: None,
            },
            audio: tape_app::PreparedFile {
                path,
                blob,
                size: source.size,
                extension: "wav",
            },
            cover: None,
        })
    }

    fn measure_loudness(
        &self,
        _: &std::path::Path,
    ) -> std::io::Result<Option<tape_core::Loudness>> {
        Ok(None)
    }

    fn waveform(&self, _: &std::path::Path, _: usize) -> std::io::Result<Option<Vec<u8>>> {
        Ok(None)
    }
}

fn import_large_artist(dir: &std::path::Path) -> MobileBridge {
    import_tracks(dir, 202)
}

fn import_tracks(dir: &std::path::Path, track_count: u32) -> MobileBridge {
    let mut config = tape_app::TapeAppConfig::new("import-test", dir.join("app.db"));
    config.files_path = dir.join("files");
    let bridge = MobileBridge::new(
        TapeApp::open_with_services(
            config,
            tape_app::TapeAppServices {
                importer: Some(Arc::new(TestImporter(track_count))),
                library_storage: Arc::new(crate::MobileLibraryStorageService::new(
                    dir.join("files"),
                    dir.join("artwork"),
                )),
                ..Default::default()
            },
        )
        .unwrap(),
    );
    wait_for_onboarding(&bridge);
    create_fixture_library(&bridge, "Test");
    wait_for_snapshot(&bridge, "library", |s| matches!(s, AppStateDto::Home(_)));
    bridge
        .dispatch_app(AppCommand::Imports(tape_app::ImportCommand::ImportPaths(
            vec![dir.join("source")],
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
    bridge
}

fn first_album_id(search: &crate::dto::SearchDto) -> Option<String> {
    search.results.iter().find_map(|hit| match hit {
        crate::dto::SearchResultDto::Album(album) => Some(album.id.clone()),
        _ => None,
    })
}

fn first_artist_id(search: &crate::dto::SearchDto) -> Option<String> {
    search.results.iter().find_map(|hit| match hit {
        crate::dto::SearchResultDto::Artist(artist) => Some(artist.id.clone()),
        _ => None,
    })
}

fn navigation_version(bridge: &MobileBridge, stack: StackDto) -> NavigationVersion {
    let AppStateDto::Home(app) = bridge.snapshot().unwrap() else {
        panic!("expected a library");
    };
    app.navigation.versions[&stack]
}

/// Show `stack` and push `route` on it.
fn push_page(bridge: &MobileBridge, stack: StackDto, route: RouteDto) {
    dispatch_library(bridge, LibraryCommand::ShowStack { stack });
    let version = navigation_version(bridge, stack);
    let command = LibraryCommand::Push {
        version,
        stack,
        route,
        title: "title".to_owned(),
        track: None,
    };
    dispatch_library(bridge, command);
    // The next push is made for the entries this one made.
    wait_for_snapshot(
        bridge,
        "the stack to change",
        |s| matches!(s, AppStateDto::Home(app) if app.navigation.versions[&stack] != version),
    );
}

fn push_album(bridge: &MobileBridge, stack: StackDto, id: String) {
    push_page(bridge, stack, RouteDto::Album { id });
}

/// Close the top entry of the stack shown.
fn close_top(bridge: &MobileBridge) {
    let AppStateDto::Home(app) = bridge.snapshot().unwrap() else {
        panic!("expected a library");
    };
    let stack = app.navigation.shown.unwrap();
    let entry = app.navigation.stacks[&stack].last().unwrap().id;
    dispatch_library(bridge, LibraryCommand::Close { stack, entry });
}

fn album_of(app: &crate::dto::AppDto) -> Option<&crate::dto::AlbumDetailDto> {
    match &app.detail {
        Some(crate::dto::DetailDto {
            item: crate::dto::DetailItemDto::Album(album),
            ..
        }) => Some(album),
        _ => None,
    }
}

fn artist_of(app: &crate::dto::AppDto) -> Option<&crate::dto::ArtistDetailDto> {
    match &app.detail {
        Some(crate::dto::DetailDto {
            item: crate::dto::DetailItemDto::Artist(artist),
            ..
        }) => Some(artist),
        _ => None,
    }
}

#[test]
fn home_replaces_the_listing_and_its_cards_open_pages_and_play_tags() {
    use crate::dto::{LibraryDataDto, PlayedItemDto};
    let dir = tempfile::tempdir().unwrap();
    let bridge = import_large_artist(dir.path());
    push_page(
        &bridge,
        StackDto::Library,
        RouteDto::Listing {
            group: LibraryGroupByDto::Track,
        },
    );
    bridge.search("Large").unwrap();
    let result = wait_for_snapshot(&bridge, "search and complete listing", |s| {
        matches!(s, AppStateDto::Home(a) if a.search.query == "Large"
            && matches!(&a.library.data, LibraryDataDto::Track(d) if d.total_count == 202))
    });
    let AppStateDto::Home(app) = result else {
        unreachable!()
    };
    dispatch_library(
        &bridge,
        LibraryCommand::ShowStack {
            stack: StackDto::Home,
        },
    );
    let before = wait_for_snapshot(&bridge, "recently imported albums", |s| {
        matches!(s, AppStateDto::Home(a)
            if matches!(&a.library.data, LibraryDataDto::Home(home) if !home.added.is_empty()))
    });
    let AppStateDto::Home(before) = before else {
        unreachable!()
    };
    assert!(before.library.listing_tags.is_none());
    let LibraryDataDto::Home(home) = before.library.data else {
        unreachable!()
    };
    let searched_album_id = first_album_id(&app.search).unwrap();
    let added = home
        .added
        .iter()
        .find(|entry| entry.album.album_id == searched_album_id)
        .unwrap();
    let album = &added.album;
    assert_eq!(album.album_title, "Large Album");
    assert_eq!(album.artist_name, "Large Artist");
    assert!(added.at_ms > 0);
    push_album(&bridge, StackDto::Home, album.album_id.clone());
    let detail = wait_for_snapshot(
        &bridge,
        "complete album",
        |s| matches!(s, AppStateDto::Home(a) if album_of(a).is_some_and(|d| d.tracks.len() == 201)),
    );
    let AppStateDto::Home(detail) = detail else {
        unreachable!()
    };
    // The page opened over Home leaves the listing as it is.
    assert!(matches!(detail.library.data, LibraryDataDto::Home(_)));
    let detail = album_of(&detail).unwrap().clone();
    // Put the later track first, so tag order differs from the album's order.
    let first = &detail.tracks[1];
    let second = &detail.tracks[0];
    bridge
        .dispatch_app(AppCommand::Tags(tape_app::TagCommand::CreateTag {
            name: "Mix".into(),
            with: Some(tape_app::NewTagContent::Track(first.id.clone().into())),
        }))
        .unwrap();
    close_top(&bridge);
    let tagged = wait_for_snapshot(&bridge, "recent tag", |s| {
        matches!(s, AppStateDto::Home(a)
            if matches!(&a.library.data, LibraryDataDto::Home(home) if !home.tags.is_empty()))
    });
    let AppStateDto::Home(tagged) = tagged else {
        unreachable!()
    };
    let LibraryDataDto::Home(home) = tagged.library.data else {
        unreachable!()
    };
    let tag = home.tags[0].id.clone();
    bridge
        .dispatch_app(AppCommand::Tags(tape_app::TagCommand::AddTracksToTag {
            tag_id: tag.clone().into(),
            track_ids: vec![second.id.clone().into()],
        }))
        .unwrap();

    push_page(
        &bridge,
        StackDto::Home,
        RouteDto::Artist {
            id: first_artist_id(&app.search).unwrap(),
        },
    );
    wait_for_snapshot(&bridge, "album-less track beyond first 200", |s| {
        matches!(s, AppStateDto::Home(a)
        if artist_of(a).is_some_and(|d|
            d.sections.albums.iter().flat_map(|album| &album.tracks)
                .chain(&d.sections.loose_tracks).any(|track| track.title == "Track 201")
                && d.sections.albums.iter().map(|album| album.tracks.len()).sum::<usize>() + d.sections.loose_tracks.len() == 202))
    });
    close_top(&bridge);
    wait_for_snapshot(&bridge, "return to Home", |s| {
        matches!(s, AppStateDto::Home(a) if a.detail.is_none()
            && a.navigation.stacks[&StackDto::Home].is_empty()
            && matches!(&a.library.data, LibraryDataDto::Home(_)))
    });
    assert!(
        bridge
            .play_collection("track", first.id.clone(), false)
            .is_err()
    );
    bridge.play_collection("tag", tag.clone(), false).unwrap();
    let played = wait_for_snapshot(&bridge, "tag playback and history", |s| {
        matches!(s, AppStateDto::Home(a)
        if a.tracklist.rows.iter().map(|row| &row.id).eq([&first.id, &second.id])
        && matches!(&a.library.data, LibraryDataDto::Home(home) if matches!(
            home.played.first().map(|played| &played.item),
            Some(PlayedItemDto::Tag { tag: played_tag }) if played_tag.id == tag
        )))
    });
    let AppStateDto::Home(played) = played else {
        unreachable!()
    };
    assert!(!played.tags.has_active_filter);

    push_page(&bridge, StackDto::Home, RouteDto::Tag { id: tag.clone() });
    wait_for_snapshot(&bridge, "tag listing after Home", |s| {
        matches!(s, AppStateDto::Home(a)
            if a.tags.tags.iter().any(|t| t.summary.id == tag && t.selected)
            && matches!(&a.library.data, LibraryDataDto::Track(d) if d.total_count == 2))
    });
}

#[test]
fn listening_stats_read_resolves_ranges_and_serializes_the_chart_data() {
    let dir = tempfile::tempdir().unwrap();
    let mut config = tape_app::TapeAppConfig::new("stats-test", dir.path().join("app.db"));
    config.files_path = dir.path().join("files");
    let bridge = MobileBridge::new(TapeApp::open(config).unwrap());
    wait_for_onboarding(&bridge);
    create_fixture_library(&bridge, "Test");
    wait_for_snapshot(&bridge, "library", |s| matches!(s, AppStateDto::Home(_)));

    let week = bridge.listening_stats(StatsRangeDto::Week).unwrap();
    let json = serde_json::to_value(week).unwrap();
    assert_eq!(json["range"], "week");
    assert_eq!(json["ranges"], serde_json::json!(["week", "month"]));
    assert_eq!(json["bucketing"], "day");
    assert_eq!(json["previousSeconds"], 0);
    assert_eq!(json["daysInRange"], 7);
    assert_eq!(json["totals"]["buckets"].as_array().unwrap().len(), 7);
    assert_eq!(json["totals"]["topTracks"], serde_json::json!([]));

    let ever = bridge
        .listening_stats(StatsRangeDto::parse("ever").unwrap())
        .unwrap();
    let json = serde_json::to_value(ever).unwrap();
    // No listen yet: a year or ever would show the same as 30 days.
    assert_eq!(json["range"], "month");
    assert_eq!(json["previousSeconds"], 0);
    assert!(StatsRangeDto::parse("day").is_err());
}

#[test]
fn a_decided_duel_ranks_its_tracks_by_elo_in_the_snapshot() {
    let dir = tempfile::tempdir().unwrap();
    let bridge = import_tracks(dir.path(), 3);
    dispatch_library(&bridge, LibraryCommand::ShowRanking);
    let ranking = |app: &crate::dto::AppDto| app.ranking.clone();
    wait_for_snapshot(
        &bridge,
        "a duel",
        |s| matches!(s, AppStateDto::Home(a) if a.ranking.loaded && a.ranking.duel.is_some()),
    );
    let shown = ranking(&app_snapshot(&bridge));
    assert_eq!((shown.rated, shown.duels), (0, 0));
    assert!(shown.ranking.is_empty());
    let duel = shown.duel.unwrap();
    assert_eq!(duel.left.rating, None);

    dispatch_library(
        &bridge,
        LibraryCommand::DecideDuel {
            left: duel.left.id.clone(),
            right: duel.right.id.clone(),
            outcome: DuelOutcomeDto::Left,
        },
    );
    wait_for_snapshot(
        &bridge,
        "the ranking",
        |s| matches!(s, AppStateDto::Home(a) if a.ranking.duels == 1),
    );
    let ranked = ranking(&app_snapshot(&bridge));
    assert_eq!(ranked.rated, 2);
    let rows: Vec<_> = ranked
        .ranking
        .iter()
        .map(|t| (t.id.as_str(), t.rating, t.duels))
        .collect();
    assert_eq!(
        rows,
        [
            (duel.left.id.as_str(), Some(1520), 1),
            (duel.right.id.as_str(), Some(1480), 1),
        ]
    );
    let json = serde_json::to_value(&ranked).unwrap();
    assert_eq!(json["ranking"][0]["rating"], 1520);
    assert!(json["ranking"][0].get("albumId").is_some());
    assert_eq!(json["duel"]["left"]["previewPlaying"], false);

    // Imported here, every track is on this phone: duels go on.
    assert!(!app_snapshot(&bridge).duel_local_only);
    dispatch_library(&bridge, LibraryCommand::SetDuelLocalOnly { on: true });
    wait_for_snapshot(
        &bridge,
        "the setting",
        |s| matches!(s, AppStateDto::Home(a) if a.duel_local_only),
    );
    assert!(app_snapshot(&bridge).ranking.duel.is_some());
}

#[test]
fn the_bridge_pages_and_edits_playback_by_absolute_tracklist_position() {
    let dir = tempfile::tempdir().unwrap();
    let bridge = import_large_artist(dir.path());
    bridge.search("Large Album").unwrap();
    let AppStateDto::Home(results) = wait_for_snapshot(
        &bridge,
        "album search",
        |s| matches!(s, AppStateDto::Home(a) if a.search.query == "Large Album" && first_album_id(&a.search).is_some()),
    ) else {
        unreachable!()
    };
    let album = first_album_id(&results.search).unwrap();
    push_album(&bridge, StackDto::Library, album.clone());
    let AppStateDto::Home(detail_app) = wait_for_snapshot(
        &bridge,
        "album",
        |s| matches!(s, AppStateDto::Home(a) if album_of(a).is_some_and(|d| d.tracks.len() == 201)),
    ) else {
        unreachable!()
    };
    let detail = album_of(&detail_app).unwrap();
    let current = detail.tracks[60].id.clone();
    bridge
        .dispatch_app(AppCommand::Playback(PlaybackCommand::PlayCollection(
            Page::Album(album.clone().into()),
            Order::StartingAt(current.clone().into()),
        )))
        .unwrap();
    let wait_for_tracklist = |what, done: &dyn Fn(&crate::dto::TracklistDto) -> bool| {
        let AppStateDto::Home(app) = wait_for_snapshot(
            &bridge,
            what,
            |s| matches!(s, AppStateDto::Home(a) if done(&a.tracklist)),
        ) else {
            unreachable!()
        };
        app.tracklist
    };
    let followed = wait_for_tracklist("starting at the requested track", &|list| {
        list.head == Some(60) && list.total_count == 201
    });
    assert_eq!((followed.visible_start, followed.visible_end), (10, 111));
    assert_eq!(followed.rows[50].id, current);

    let player_version = wait_for_snapshot(
        &bridge,
        "player loaded",
        |s| matches!(s, AppStateDto::Home(a) if a.player.as_ref().is_some_and(|p| p.track_id.as_ref() == Some(&current))),
    );
    let AppStateDto::Home(player_app) = player_version else {
        unreachable!()
    };
    let player_version = player_app.player.unwrap().version;
    dispatch_playback(
        &bridge,
        PlaybackBridgeCommand::Seek {
            version: player_version,
            position_ms: 600,
        },
    );
    wait_for_snapshot(&bridge, "seek", |s| {
        matches!(s, AppStateDto::Home(a) if a.player.as_ref().is_some_and(
            |p| p.track_id.as_ref() == Some(&current) && p.position_ms == 600))
    });
    // Stale PlayerVersion seek is ignored.
    dispatch_playback(
        &bridge,
        PlaybackBridgeCommand::Seek {
            version: PlayerVersion::default(),
            position_ms: 100,
        },
    );

    bridge
        .queue_source("album".into(), album.clone(), false)
        .unwrap();
    let queued_list = wait_for_tracklist("queued album", &|list| list.queue_len == 201);
    assert_eq!(queued_list.total_count, 402);
    let stale_tracklist_version = followed.version;
    // Stale TracklistVersion edit is ignored.
    dispatch_playback(
        &bridge,
        PlaybackBridgeCommand::RemoveTracklistEntry {
            version: stale_tracklist_version,
            position: 61,
        },
    );
    // Page around the Queue / Next up boundary (head=60, Queue=61..262, Next up=262..402).
    dispatch_playback(
        &bridge,
        PlaybackBridgeCommand::ReadTracklistPage { start: Some(250) },
    );
    let page = wait_for_tracklist("page across queue boundary", &|list| {
        list.visible_start == 250
    });
    assert_eq!(page.version, queued_list.version);
    assert_eq!(page.visible_end, 350);
    assert_eq!(page.rows.len(), 100);
    assert_eq!(page.head, Some(60));
    let queued_row = page.rows[0].id.clone(); // pos 250 (inside Queue)
    let next_row = page.rows[12].id.clone(); // pos 262 (first in Next up)
    // The first of Next up into the Queue, then the Queue's old first out
    // to the start of Next up: the two trade sections.
    dispatch_playback(
        &bridge,
        PlaybackBridgeCommand::MoveTracklistEntry {
            version: page.version,
            from: 262,
            to: 250,
            queued: true,
        },
    );
    let moved_in = wait_for_tracklist("move into the Queue", &|list| {
        list.queue_len == 202 && list.rows[0].id == next_row && list.rows[1].id == queued_row
    });
    dispatch_playback(
        &bridge,
        PlaybackBridgeCommand::MoveTracklistEntry {
            version: moved_in.version,
            from: 251,
            to: 262,
            queued: false,
        },
    );
    let swapped = wait_for_tracklist("move out of the Queue", &|list| {
        list.queue_len == 201 && list.rows[0].id == next_row && list.rows[12].id == queued_row
    });
    assert_ne!(swapped.version, page.version);
    dispatch_playback(
        &bridge,
        PlaybackBridgeCommand::RemoveTracklistEntry {
            version: swapped.version,
            position: 250,
        },
    );
    let removed = wait_for_tracklist("remove from a later page", &|list| {
        list.queue_len == 200 && list.rows[0].id == page.rows[1].id
    });

    // Jumping to a track moves only head without changing tracklist order.
    dispatch_playback(
        &bridge,
        PlaybackBridgeCommand::ActivateTracklistEntry {
            version: removed.version,
            position: 250,
            play: true,
        },
    );
    let activated_queue = wait_for_tracklist("activate queued entry", &|list| {
        list.head == Some(250) && list.queue_len == 10 && list.total_count == 401
    });
    assert_eq!(activated_queue.rows[0].id, page.rows[1].id);

    bridge.clear_queue().unwrap();
    wait_for_tracklist("clear only the queue", &|list| {
        list.queue_len == 0 && list.total_count == 391
    });
    bridge.queue_source("track".into(), current, true).unwrap();
    wait_for_tracklist("play next", &|list| list.queue_len == 1);
    dispatch_playback(
        &bridge,
        PlaybackBridgeCommand::SetRepeat {
            repeat: crate::dto::RepeatDto::All,
        },
    );
    wait_for_tracklist("repeat all", &|list| {
        list.repeat == crate::dto::RepeatDto::All
    });
    dispatch_playback(
        &bridge,
        PlaybackBridgeCommand::ReadTracklistPage { start: None },
    );
    wait_for_tracklist("follow the new head", &|list| list.visible_start == 200);
    bridge.clear_tracklist().unwrap();
    let cleared = wait_for_tracklist("clear upcoming and queued entries", &|list| {
        list.queue_len == 0 && list.total_count == 251
    });
    assert_eq!(cleared.head, Some(250));
    assert_eq!(cleared.visible_end, 251);

    // A tapped track plays now, right after the current one: the tape stays.
    let tapped = detail.tracks[10].id.clone();
    bridge.play_track(&tapped).unwrap();
    let inserted = wait_for_tracklist("the tapped track playing", &|list| {
        list.head == Some(251) && list.total_count == 252
    });
    let row = inserted
        .rows
        .iter()
        .find(|row| row.position == 251)
        .unwrap();
    assert_eq!(row.id, tapped);
}

#[test]
fn tag_management_changes_the_catalog() {
    use crate::dto::{LibraryDataDto, TrackSortAttributeDto};

    let dir = tempfile::tempdir().unwrap();
    let bridge = import_tracks(dir.path(), 3);
    bridge.search("Large Album").unwrap();
    let AppStateDto::Home(app) = wait_for_snapshot(
        &bridge,
        "album search",
        |s| matches!(s, AppStateDto::Home(a) if a.search.query == "Large Album" && first_album_id(&a.search).is_some()),
    ) else {
        unreachable!()
    };
    let previous_version = app.library.version;
    let album_id = first_album_id(&app.search).unwrap();
    push_album(&bridge, StackDto::Library, album_id.clone());
    let AppStateDto::Home(app) = wait_for_snapshot(
        &bridge,
        "album page",
        |s| matches!(s, AppStateDto::Home(a) if album_of(a).is_some_and(|d| d.tracks.len() == 3)),
    ) else {
        unreachable!()
    };
    let album = album_of(&app).unwrap();
    let first = album.tracks[0].id.clone();
    let second = album.tracks[1].id.clone();
    let third = album.tracks[2].id.clone();
    let album_len = album.tracks.len() as u32;
    bridge
        .create_tag(
            "Favorites".into(),
            Some("track".into()),
            Some(first.clone()),
        )
        .unwrap();
    let AppStateDto::Home(app) = wait_for_snapshot(
        &bridge,
        "new tag",
        |s| matches!(s, AppStateDto::Home(a) if a.tags.tags.iter().any(|tag| tag.summary.name == "Favorites")),
    ) else {
        unreachable!()
    };
    let tag_id = app
        .tags
        .tags
        .into_iter()
        .find(|tag| tag.summary.name == "Favorites")
        .unwrap()
        .summary
        .id;
    bridge.load_track_tags(first.clone()).unwrap();
    wait_for_snapshot(&bridge, "track membership", |s| {
        matches!(s, AppStateDto::Home(a) if a.track_tags.track_id.as_ref() == Some(&first)
            && a.track_tags.tag_ids == [tag_id.clone()])
    });
    bridge
        .toggle_track_tag(first.clone(), tag_id.clone())
        .unwrap();
    wait_for_snapshot(&bridge, "track membership removed", |s| {
        matches!(s, AppStateDto::Home(a) if a.track_tags.track_id.as_ref() == Some(&first)
            && a.track_tags.tag_ids.is_empty())
    });
    bridge
        .add_tracks_to_tag(tag_id.clone(), vec![first.clone()])
        .unwrap();
    wait_for_snapshot(
        &bridge,
        "track membership added again",
        |s| matches!(s, AppStateDto::Home(a) if a.track_tags.tag_ids == [tag_id.clone()]),
    );
    bridge.rename_tag(tag_id.clone(), "Mix".into()).unwrap();
    bridge
        .set_tag_description(tag_id.clone(), Some("For later".into()))
        .unwrap();
    wait_for_snapshot(&bridge, "tag edits", |s| {
        matches!(s, AppStateDto::Home(a) if a.tags.tags.iter().any(|tag| tag.summary.id == tag_id
            && tag.summary.name == "Mix" && tag.summary.description.as_deref() == Some("For later")))
    });
    bridge.set_tag_description(tag_id.clone(), None).unwrap();
    wait_for_snapshot(&bridge, "description cleared", |s| {
        matches!(s, AppStateDto::Home(a) if a.tags.tags.iter().any(|tag| tag.summary.id == tag_id
            && tag.summary.description.is_none()))
    });
    bridge
        .add_albums_to_tag(tag_id.clone(), vec![album_id.clone()])
        .unwrap();
    push_page(
        &bridge,
        StackDto::Library,
        RouteDto::Tag { id: tag_id.clone() },
    );
    wait_for_snapshot(
        &bridge,
        "tag tracks",
        |s| matches!(s, AppStateDto::Home(a) if matches!(&a.library.data, LibraryDataDto::Track(d) if d.total_count == 3)),
    );
    // A stale catalog version (from Albums before opening the tag) is ignored.
    dispatch_library(
        &bridge,
        LibraryCommand::SortTracks {
            version: previous_version,
            attribute: TrackSortAttributeDto::Duration,
            ascending: false,
        },
    );
    dispatch_library(
        &bridge,
        LibraryCommand::SortTracks {
            version: library_version(&bridge),
            attribute: TrackSortAttributeDto::Title,
            ascending: true,
        },
    );
    wait_for_snapshot(&bridge, "three tagged tracks sorted by title", |s| {
        matches!(s, AppStateDto::Home(a) if matches!(&a.library.data, LibraryDataDto::Track(d)
            if d.total_count == 3 && d.sort[0].attribute == TrackSortAttributeDto::Title)
            && !a.library.local_only
            && a.tags.tags.iter().any(|tag| tag.summary.id == tag_id && tag.selected))
    });
    dispatch_library(
        &bridge,
        LibraryCommand::SortTracks {
            version: library_version(&bridge),
            attribute: TrackSortAttributeDto::TagOrder,
            ascending: false,
        },
    );
    bridge
        .move_tracks_in_tag(tag_id.clone(), vec![third.clone()], "before", first.clone())
        .unwrap();
    bridge
        .move_tracks_in_tag(tag_id.clone(), vec![first.clone()], "after", second.clone())
        .unwrap();
    wait_for_snapshot(&bridge, "custom tag order", |s| {
        matches!(s, AppStateDto::Home(a) if matches!(&a.library.data, LibraryDataDto::Track(d)
            if d.sort[0].attribute == TrackSortAttributeDto::TagOrder && d.sort[0].ascending
            && d.rows.iter().map(|row| &row.id).eq([&third, &second, &first])))
    });
    assert!(
        bridge
            .move_tracks_in_tag(tag_id.clone(), vec![first.clone()], "around", second)
            .is_err()
    );
    bridge
        .create_tag(
            "From album".into(),
            Some("album".into()),
            Some(album_id.clone()),
        )
        .unwrap();
    wait_for_snapshot(&bridge, "tag created with an album", |s| {
        matches!(s, AppStateDto::Home(a) if a.tags.tags.iter()
            .any(|tag| tag.summary.name == "From album" && tag.summary.files.tracks == album_len))
    });
    assert!(
        bridge
            .create_tag("Broken".into(), Some("playlist".into()), Some(album_id))
            .is_err()
    );
    bridge.delete_tag(tag_id).unwrap();
    wait_for_snapshot(
        &bridge,
        "tag deleted",
        |s| matches!(s, AppStateDto::Home(a) if a.tags.tags.len() == 1),
    );
}

#[test]
fn deleting_tracks_removes_a_track_then_the_rest_of_its_album() {
    use crate::dto::{LibraryDataDto, TrackSortAttributeDto};

    let dir = tempfile::tempdir().unwrap();
    let bridge = import_tracks(dir.path(), 3);
    push_page(
        &bridge,
        StackDto::Library,
        RouteDto::Listing {
            group: LibraryGroupByDto::Track,
        },
    );
    let AppStateDto::Home(app) = wait_for_snapshot(
        &bridge,
        "three tracks",
        |s| matches!(s, AppStateDto::Home(a) if matches!(&a.library.data, LibraryDataDto::Track(d) if d.total_count == 3)),
    ) else {
        unreachable!()
    };
    let LibraryDataDto::Track(tracks) = app.library.data else {
        unreachable!()
    };
    assert_eq!(
        tracks
            .sort
            .iter()
            .map(|key| (&key.attribute, key.ascending))
            .collect::<Vec<_>>(),
        [
            (&TrackSortAttributeDto::Artist, true),
            (&TrackSortAttributeDto::AlbumYear, true),
            (&TrackSortAttributeDto::Album, true),
            (&TrackSortAttributeDto::TrackNumber, true),
        ]
    );
    let track = &tracks.rows[0];
    let album = track.album_id.clone().unwrap();
    bridge
        .delete_tracks(DownloadScope::Track(track.id.clone().into()))
        .unwrap();
    wait_for_snapshot(&bridge, "one track deleted", |s| {
        matches!(s, AppStateDto::Home(a) if matches!(&a.library.data, LibraryDataDto::Track(d)
            if d.total_count == 2 && d.rows.iter().all(|row| row.id != track.id)))
    });
    bridge
        .delete_tracks(DownloadScope::Albums(vec![album.into()]))
        .unwrap();
    wait_for_snapshot(
        &bridge,
        "album deleted",
        |s| matches!(s, AppStateDto::Home(a) if matches!(&a.library.data, LibraryDataDto::Track(d) if d.total_count == 0)),
    );
}

#[test]
fn the_observer_pushes_the_state_then_only_what_changed() {
    let dir = tempfile::tempdir().unwrap();
    let mut config = tape_app::TapeAppConfig::new("bridge-test", dir.path().join("app.db"));
    config.files_path = dir.path().join("files");
    let bridge = crate::open_android_app_shell(config, dir.path().join("cache"), None).unwrap();
    wait_for_onboarding(&bridge);
    create_fixture_library(&bridge, "Test");
    wait_for_snapshot(&bridge, "the library", |snapshot| {
        matches!(snapshot, AppStateDto::Home(_))
    });
    bridge
        .dispatch_app(AppCommand::Tags(tape_app::TagCommand::CreateTag {
            name: "Offline".into(),
            with: None,
        }))
        .unwrap();
    wait_for_snapshot(
        &bridge,
        "the tag",
        |snapshot| matches!(snapshot, AppStateDto::Home(app) if app.tags.tags.len() == 1),
    );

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
    assert_eq!(
        full["app"]["trackTags"],
        serde_json::json!({ "trackId": null, "tagIds": [] })
    );
    assert_eq!(
        full["app"]["downloads"]["autoDownloadStopped"],
        serde_json::Value::Null
    );
    assert_eq!(full["app"]["autoDownloadMarginBytes"], 5_000_000_000_u64);
    assert_eq!(full["app"]["autoDownloadLibrary"], false);
    assert_eq!(full["app"]["library"]["localOnly"], false);
    let tag = &full["app"]["tags"]["tags"][0];
    assert_eq!(tag["autoDownload"], false);
    let tag_id = tag["id"].as_str().unwrap();

    dispatch_library(
        &bridge,
        LibraryCommand::ShowStack {
            stack: StackDto::Home,
        },
    );
    let patch = received("the home view", &|m| {
        m["patch"]["library"]["data"]["kind"] == "home"
    });
    let library = &patch["patch"]["library"];
    assert_eq!(library.get("listingTags"), Some(&serde_json::Value::Null));
    assert_eq!(library.get("scrollKey"), Some(&serde_json::Value::Null));
    let home = &library["data"];
    assert_eq!(home["libraryIsEmpty"], true);
    assert_eq!(home["played"], serde_json::json!([]));
    assert_eq!(home["added"], serde_json::json!([]));
    assert_eq!(home["tags"][0]["id"], tag_id);

    bridge.search("nothing here").unwrap();
    let patch = received("the answer", &|m| {
        m["patch"]["search"]["query"] == "nothing here"
    });
    let fields: Vec<&String> = patch["patch"].as_object().unwrap().keys().collect();
    assert_eq!(fields, ["search"]);
    assert!(
        patch["patch"]["search"]["results"]
            .as_array()
            .unwrap()
            .is_empty()
    );

    bridge.set_auto_download_tag(tag_id.into(), true).unwrap();
    let patch = received("the kept tag", &|m| {
        m["patch"]["tags"]["tags"][0]["autoDownload"] == true
    });
    assert_eq!(patch["patch"]["tags"]["tags"][0]["id"], tag_id);
    assert_eq!(patch["patch"]["tags"]["tags"][0]["selected"], false);
    bridge.set_auto_download_library(true).unwrap();
    received("the kept library", &|m| {
        m["patch"]["autoDownloadLibrary"] == true
    });
    bridge.set_auto_download_tag(tag_id.into(), false).unwrap();
    received("the tag no longer kept", &|m| {
        m["patch"]["tags"]["tags"][0]["autoDownload"] == false
    });

    assert_eq!(full["app"]["theme"], "system");
    bridge.set_theme("dark").unwrap();
    received("the theme", &|m| m["patch"]["theme"] == "dark");
    assert!(bridge.set_theme("sepia").is_err());

    assert_eq!(full["app"]["railSide"], "left");
    bridge.set_rail_side("right").unwrap();
    received("the scrollbar side", &|m| m["patch"]["railSide"] == "right");
    assert_eq!(app_snapshot(&bridge).rail_side, RailSideDto::Right);
    assert!(bridge.set_rail_side("center").is_err());

    bridge.set_auto_download_margin(20_000_000_000).unwrap();
    received("the free-space margin", &|m| {
        m["patch"]["autoDownloadMarginBytes"] == 20_000_000_000_u64
    });

    bridge.set_notification_preferences(false).unwrap();
    let patch = received("download error notifications disabled", &|m| {
        m["patch"]["notificationSettings"]["downloadErrors"] == false
    });
    assert!(
        patch["patch"]["notificationSettings"]
            .get("nowPlaying")
            .is_none()
    );

    dispatch_library(&bridge, LibraryCommand::SetLocalOnly { local_only: true });
    received("the local-only filter", &|m| {
        m["patch"]["library"]["localOnly"] == true
    });
    wait_for_snapshot(&bridge, "the updated snapshot", |snapshot| {
        matches!(snapshot, AppStateDto::Home(app)
            if app.library.local_only && app.auto_download_margin_bytes == 20_000_000_000
                && app.auto_download_library && !app.tags.tags[0].auto_download)
    });
    bridge.set_auto_download_library(false).unwrap();
    received("the library no longer kept", &|m| {
        m["patch"]["autoDownloadLibrary"] == false
    });

    bridge.load_track_tags("1:1".into()).unwrap();
    let patch = received("track tags", &|m| m["patch"].get("trackTags").is_some());
    assert_eq!(
        patch,
        serde_json::json!({ "patch": { "trackTags": { "trackId": "1:1", "tagIds": [] } } })
    );
    bridge.stop_observing();
}

#[test]
fn scopes_and_storage_kinds_come_from_the_ui_by_name() {
    assert_eq!(
        parse_scope("album", "a".into()).unwrap(),
        DownloadScope::Albums(vec!["a".into()])
    );
    let file = tape_core::BlobId([7; 32]);
    assert_eq!(
        parse_scope("files", format!("[\"{}\"]", file.to_text())).unwrap(),
        DownloadScope::Files(vec![file])
    );
    assert!(parse_scope("files", "[\"b\"]".into()).is_err());
    assert!(parse_scope("files", file.to_text()).is_err());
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

fn app_snapshot(bridge: &MobileBridge) -> Box<crate::dto::AppDto> {
    let AppStateDto::Home(app) = bridge.snapshot().unwrap() else {
        panic!("expected an open library");
    };
    app
}

fn library_version(bridge: &MobileBridge) -> CatalogVersion {
    app_snapshot(bridge).library.version
}

fn dispatch_library(bridge: &MobileBridge, command: LibraryCommand) {
    bridge
        .dispatch_library(serde_json::from_str(&serde_json::to_string(&command).unwrap()).unwrap())
        .unwrap();
}

fn dispatch_playback(bridge: &MobileBridge, command: PlaybackBridgeCommand) {
    bridge
        .dispatch_playback(serde_json::from_str(&serde_json::to_string(&command).unwrap()).unwrap())
        .unwrap();
}

#[test]
fn share_sources_name_what_is_exported() {
    assert_eq!(
        ShareSourceDto::Track.scope("1:1".into()),
        ExportScope::Tracks(vec!["1:1".into()])
    );
    assert_eq!(
        ShareSourceDto::Album.scope("a".into()),
        ExportScope::Albums(vec!["a".into()])
    );
    assert_eq!(
        ShareSourceDto::Artist.scope("b".into()),
        ExportScope::Artists(vec!["b".into()])
    );
    assert_eq!(
        ShareSourceDto::Tag.scope("c".into()),
        ExportScope::Tag("c".into())
    );
}

#[test]
fn receiving_with_an_invalid_code_shows_the_failure_until_dismissed() {
    let dir = tempfile::tempdir().unwrap();
    let mut config = tape_app::TapeAppConfig::new("bridge-test", dir.path().join("app.db"));
    config.files_path = dir.path().join("files");
    let bridge = crate::open_android_app_shell(config, dir.path().join("cache"), None).unwrap();
    wait_for_onboarding(&bridge);
    create_fixture_library(&bridge, "Test");
    wait_for_snapshot(&bridge, "open library", |s| {
        matches!(s, AppStateDto::Home(_))
    });
    let share = |snapshot: &AppStateDto| match snapshot {
        AppStateDto::Home(app) => app.status.share.clone(),
        _ => None,
    };
    bridge
        .dispatch_library(LibraryCommand::ShareReceive {
            code: "AAAA-AAAA-AAAA".into(),
        })
        .unwrap();
    wait_for_snapshot(&bridge, "failed share", |s| {
        matches!(share(s), Some(crate::dto::ShareDto::Failed { .. }))
    });
    bridge.dispatch_library(LibraryCommand::ShareClose).unwrap();
    wait_for_snapshot(&bridge, "dismissed share", |s| share(s).is_none());
}

#[test]
fn mobile_command_types_are_current() {
    use ts_rs::{Config, TS};
    let config = Config::default();
    let mut types = String::from(
        "// Generated by the tape-mobile mobile_command_types_are_current test.\n\
         export type CatalogVersion = string & { readonly __brand: \"CatalogVersion\" };\n\
         export type NavigationVersion = string & { readonly __brand: \"NavigationVersion\" };\n\
         export type TracklistVersion = string & { readonly __brand: \"TracklistVersion\" };\n\
         export type PlayerVersion = string & { readonly __brand: \"PlayerVersion\" };\n",
    );
    for declaration in [
        LibraryGroupByDto::decl(&config),
        StackDto::decl(&config),
        RouteDto::decl(&config),
        TrackSortAttributeDto::decl(&config),
        AlbumSortAttributeDto::decl(&config),
        RepeatDto::decl(&config),
        RailSideDto::decl(&config),
        DuelOutcomeDto::decl(&config),
        ShareSourceDto::decl(&config),
        LibraryCommand::decl(&config),
        PlaybackBridgeCommand::decl(&config),
    ] {
        types.push_str("export ");
        types.push_str(&declaration);
        types.push('\n');
    }
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/library-command.ts");
    if std::env::var_os("TAPE_GENERATE_MOBILE_TYPES").is_some() {
        std::fs::write(path, types).unwrap();
    } else {
        assert_eq!(
            std::fs::read_to_string(path).unwrap(),
            types,
            "regenerate with TAPE_GENERATE_MOBILE_TYPES=1 cargo test -p tape-mobile mobile_command_types_are_current"
        );
    }
}
