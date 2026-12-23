use std::time::Duration;

use tempfile::TempDir;
use tokio::sync::watch;

use std::path::{Path, PathBuf};
use std::sync::Arc;

use crate::{GroupBy, RequestType, TagSelection};
use tape_core::BlobId;

/// The image a test tag is created with: not a file on the device.
pub(crate) fn test_cover() -> tape_core::ops::Cover {
    tape_core::ops::Cover {
        blob: BlobId([66; 32]),
        size: 1,
    }
}

#[test]
fn recorded_listen_is_published_in_requested_statistics() {
    let dir = tempfile::tempdir().unwrap();
    let app = open_with_storage(dir.path());
    let view = app_with_library(&app);
    let catalog = library_catalog(&app);
    app.inner.runtime.block_on(async {
        let ids = catalog.register_tracks(vec![plain_track(1)]).await.unwrap();
        catalog.record_play(&ids[0], 60).await.unwrap();
        catalog.record_play(&ids[0], 65).await.unwrap();
    });
    view.commands
        .dispatch(crate::AppCommand::Catalog(
            crate::CatalogCommand::ShowListeningStats {
                range: crate::StatsRange::Month,
            },
        ))
        .unwrap();
    let stats = wait_for(view.views.listening_stats.updates.clone(), |v| {
        v.totals.listens == 2
    });
    assert_eq!(
        (
            stats.totals.seconds,
            stats.totals.tracks,
            stats.totals.library_tracks
        ),
        (125, 1, 1)
    );
    // Listened to today only: a year would show the same as 30 days.
    assert_eq!(
        stats.ranges,
        vec![crate::StatsRange::Week, crate::StatsRange::Month]
    );
    assert_eq!((stats.days_in_range, stats.totals.buckets.len()), (30, 30));
    assert_eq!(stats.totals.buckets.last().unwrap().value, 125);
    view.commands
        .dispatch(crate::AppCommand::Catalog(
            crate::CatalogCommand::ShowListeningStats {
                range: crate::StatsRange::Week,
            },
        ))
        .unwrap();
    let stats = wait_for(view.views.listening_stats.updates.clone(), |v| {
        v.range == crate::StatsRange::Week
    });
    assert_eq!((stats.totals.listens, stats.totals.buckets.len()), (2, 7));

    // Not offered yet: shown as the longest range offered.
    view.commands
        .dispatch(crate::AppCommand::Catalog(
            crate::CatalogCommand::ShowListeningStats {
                range: crate::StatsRange::Ever,
            },
        ))
        .unwrap();
    wait_for(view.views.listening_stats.updates, |v| {
        v.range == crate::StatsRange::Month
    });

    let csv = app
        .inner
        .runtime
        .block_on(app.listens_csv(crate::StatsRange::Week))
        .unwrap();
    let lines: Vec<&str> = csv.lines().collect();
    assert_eq!(
        lines[0],
        "ended_at,track,artists,album,device,seconds_heard,track_duration_seconds"
    );
    assert_eq!(lines.len(), 3);
    assert!(lines[1].contains(",Track 1,Artist,,"), "{}", lines[1]);
    assert!(lines[1].ends_with(",60,180") && lines[2].ends_with(",65,180"));
}

#[test]
fn a_decided_duel_updates_the_ratings_and_order_of_the_track_listing() {
    use tape_core::{TrackSort, TrackSortOrder};
    let (_dir, _app, view) = app_with_two_local_tracks();
    let by_elo = TrackSortOrder::new(TrackSort::Elo, false);
    let catalog = view.views.catalog.updates.clone();
    catalog_command(&view, full_library(crate::GroupBy::Track, false));
    catalog_command(&view, crate::CatalogCommand::RefreshLibrary);
    wait_for(catalog.clone(), |shown| tracks_total(shown) == Some(4));
    sort_tracks(&view, by_elo);
    let before = wait_for(catalog.clone(), |shown| {
        tracks_sort_and_total(shown).is_some_and(|(sort, n)| n == 4 && sort[0] == by_elo)
    });
    let before = track_rows(&before);
    assert!(before.iter().all(|row| row.rating.is_none()));
    assert!(before.iter().all(|row| row.size_bytes > Some(0)));

    catalog_command(&view, crate::CatalogCommand::ShowRanking);
    let duel = wait_for(view.views.ranking.updates.clone(), |v| v.loaded)
        .duel
        .unwrap();
    // The right track wins: it goes first, then the loser. The tracks that
    // never dueled come last.
    let (loser, winner) = (duel.left.id, duel.right.id);
    catalog_command(
        &view,
        crate::CatalogCommand::DecideDuel {
            left: loser.clone(),
            right: winner.clone(),
            outcome: crate::DuelOutcome::Right,
        },
    );
    let after = wait_for(catalog, |shown| {
        track_rows(shown).iter().any(|row| row.rating.is_some())
    });
    let after = track_rows(&after);
    assert_eq!((&after[0].id, after[0].rating), (&winner, Some(1520)));
    assert_eq!((&after[1].id, after[1].rating), (&loser, Some(1480)));
    assert!(after[2..].iter().all(|row| row.rating.is_none()));
}

#[test]
fn a_decided_duel_rates_its_tracks_and_shows_another() {
    let dir = tempfile::tempdir().unwrap();
    let app = open_with_storage(dir.path());
    let view = app_with_library(&app);
    let catalog = library_catalog(&app);
    app.inner.runtime.block_on(async {
        catalog
            .register_tracks((1..=4).map(plain_track).collect())
            .await
            .unwrap();
    });
    let catalog_command = |command| {
        view.commands
            .dispatch(crate::AppCommand::Catalog(command))
            .unwrap()
    };
    let decide = |duel: &crate::Duel| crate::CatalogCommand::DecideDuel {
        left: duel.left.id.clone(),
        right: duel.right.id.clone(),
        outcome: crate::DuelOutcome::Left,
    };
    catalog_command(crate::CatalogCommand::ShowRanking);
    let shown = wait_for(view.views.ranking.updates.clone(), |v| v.loaded);
    assert!(shown.ranking.is_empty());
    let first = shown.duel.unwrap();
    assert_ne!(first.left.id, first.right.id);
    assert_eq!((first.left.rating, first.right.duels), (None, 0));

    catalog_command(decide(&first));
    // A second click on the same duel: the next duel, of the two other
    // tracks (the last duel's wait), is shown by then, so it is ignored.
    catalog_command(decide(&first));
    let decided = wait_for(view.views.ranking.updates.clone(), |v| v.duels == 1);
    let ranked: Vec<_> = decided
        .ranking
        .iter()
        .map(|track| (track.id.clone(), track.rating, track.duels))
        .collect();
    assert_eq!(
        ranked,
        [
            (first.left.id.clone(), Some(1520), 1),
            (first.right.id.clone(), Some(1480), 1),
        ]
    );
    let second = decided.duel.unwrap();
    for id in [&second.left.id, &second.right.id] {
        assert!(id != &first.left.id && id != &first.right.id);
    }
    catalog_command(decide(&second));
    let decided = wait_for(view.views.ranking.updates.clone(), |v| v.duels >= 2);
    assert_eq!((decided.rated, decided.duels), (4, 2));
}

use crate::{
    ArtworkThumbnailSpec, DeviceSettingsChange, LibraryStorageService, OnboardingCommand,
    StateView, StatusViewModel, TapeApp, TapeAppConfig, TapeAppServices, TapeMode,
};

#[test]
fn settings_changed_in_onboarding_are_visible_in_app_mode() {
    let dir = tempfile::tempdir().unwrap();
    let app = open_with_storage(dir.path());
    let StateView::Onboarding(onboarding) = app.view_state() else {
        panic!("a fresh app should start in onboarding mode");
    };
    let device = app.device();
    onboarding
        .commands
        .dispatch(OnboardingCommand::UpdateDeviceSettings(
            DeviceSettingsChange::SetTheme(crate::ThemeChoice::Dark),
        ))
        .unwrap();
    let settings = wait_for(onboarding.views.settings.updates, |next| {
        next.theme == crate::ThemeChoice::Dark
    });
    let view = app_with_library(&app);
    assert!(Arc::ptr_eq(&device, &app.device()));
    assert_eq!(view.views.settings.view, settings);
}

#[test]
fn fast_settings_edits_persist_both_fields() {
    let dir = tempfile::tempdir().unwrap();
    let app = open_with_storage(dir.path());
    let view = app_with_library(&app);
    for change in [
        DeviceSettingsChange::SetTheme(crate::ThemeChoice::Light),
        DeviceSettingsChange::SetRowDensity(crate::RowDensity::Compact),
    ] {
        dispatch(&view, crate::AppCommand::UpdateDeviceSettings(change));
    }
    let settings = wait_for(view.views.settings.updates, |settings| {
        settings.row_density == crate::RowDensity::Compact
    });
    assert_eq!(settings.theme, crate::ThemeChoice::Light);
    let device = app.device();
    assert_eq!(
        app.inner.runtime.block_on(device.store.device_settings()),
        settings
    );
}

#[test]
fn notification_preference_patches_do_not_overwrite_other_fast_changes() {
    let dir = tempfile::tempdir().unwrap();
    let app = open_with_storage(dir.path());
    let view = app_with_library(&app);
    view.commands
        .dispatch(crate::AppCommand::UpdateDeviceSettings(
            DeviceSettingsChange::SetDownloadErrorNotifications(false),
        ))
        .unwrap();
    // This second toggle deliberately has no snapshot/acknowledgment in between.
    view.commands
        .dispatch(crate::AppCommand::UpdateDeviceSettings(
            DeviceSettingsChange::SetNowPlayingNotifications(true),
        ))
        .unwrap();
    let preferences = wait_for(view.views.settings.updates, |settings| {
        !settings.notifications.download_errors && settings.notifications.now_playing
    })
    .notifications;
    assert_eq!(
        preferences,
        crate::NotificationPreferences {
            download_errors: false,
            now_playing: true
        }
    );
}

#[test]
fn unanswered_notification_permission_does_not_block_app_commands_or_duplicate_prompts() {
    use tape_notifications::{Notification, NotificationFuture, Notifications, Permission};
    struct Waiting(std::sync::mpsc::Sender<&'static str>);
    impl Notifications for Waiting {
        fn permission_status(&self) -> NotificationFuture<'_, Permission> {
            Box::pin(async {
                self.0.send("refresh").unwrap();
                std::future::pending().await
            })
        }
        fn request_permission(&self) -> NotificationFuture<'_, Permission> {
            Box::pin(async {
                self.0.send("request").unwrap();
                std::future::pending().await
            })
        }
        fn show(&self, _: Notification) -> NotificationFuture<'_, ()> {
            Box::pin(async { Ok(()) })
        }
        fn dismiss(&self, _: String) -> NotificationFuture<'_, ()> {
            Box::pin(async { Ok(()) })
        }
    }
    let dir = tempfile::tempdir().unwrap();
    let (tx, rx) = std::sync::mpsc::channel();
    let app = open_app(
        TapeAppConfig::new("notification-device", dir.path().join("device.db")),
        TapeAppServices {
            notifications: Arc::new(Waiting(tx)),
            ..storage_services(dir.path(), None)
        },
    );
    let view = app_with_library(&app);
    for _ in 0..2 {
        view.commands
            .dispatch(crate::AppCommand::Notifications(
                crate::NotificationCommand::RefreshNotificationPermission,
            ))
            .unwrap();
    }
    assert_eq!(rx.recv_timeout(Duration::from_secs(2)).unwrap(), "refresh");
    for _ in 0..2 {
        view.commands
            .dispatch(crate::AppCommand::Notifications(
                crate::NotificationCommand::RequestNotificationPermission,
            ))
            .unwrap();
    }
    assert_eq!(rx.recv_timeout(Duration::from_secs(2)).unwrap(), "request");
    view.commands
        .dispatch(crate::AppCommand::Catalog(
            crate::CatalogCommand::SearchPalette("still responsive".into()),
        ))
        .unwrap();
    let search = wait_for(view.views.search_palette.updates, |palette| {
        palette.query == "still responsive"
    });
    assert_eq!(search.query, "still responsive");
    assert!(
        rx.try_recv().is_err(),
        "duplicate native requests must be suppressed"
    );
    app.enter_onboarding(app.device()); // Aborts both unanswered session tasks.
    assert_eq!(app.session().mode, TapeMode::Onboarding);
}

/// Hands the test every notification shown.
struct Recorder(
    tokio::sync::mpsc::UnboundedSender<tape_notifications::Notification>,
    Option<tokio::sync::mpsc::UnboundedSender<String>>,
);
impl tape_notifications::Notifications for Recorder {
    fn permission_status(
        &self,
    ) -> tape_notifications::NotificationFuture<'_, tape_notifications::Permission> {
        Box::pin(async { Ok(tape_notifications::Permission::Granted) })
    }
    fn request_permission(
        &self,
    ) -> tape_notifications::NotificationFuture<'_, tape_notifications::Permission> {
        panic!("an event must not request permission")
    }
    fn show(
        &self,
        notification: tape_notifications::Notification,
    ) -> tape_notifications::NotificationFuture<'_, ()> {
        self.0.send(notification).unwrap();
        Box::pin(async { Ok(()) })
    }
    fn dismiss(&self, id: String) -> tape_notifications::NotificationFuture<'_, ()> {
        if let Some(dismissed) = &self.1 {
            dismissed.send(id).unwrap();
        }
        Box::pin(async { Ok(()) })
    }
}

#[test]
fn a_peer_gone_after_the_click_notifies_by_its_name() {
    let laptop_dir = tempfile::tempdir().unwrap();
    let album = music(laptop_dir.path(), SIMPLE);
    let phone_dir = tempfile::tempdir().unwrap();
    let laptop = open_networked(laptop_dir.path(), "Laptop");
    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
    let phone = open_networked_notifying(phone_dir.path(), "Phone", Arc::new(Recorder(tx, None)));
    let (laptop_view, phone_view) = create_and_join(&laptop, &phone);
    import(&laptop_view, &album, |import| import.imported == 2);
    until_reported("the laptop on the phone's rows", &phone_view, |rows| {
        rows.len() == 2 && rows.iter().all(|row| !row.reported_on.is_empty())
    });
    let laptop_peer = laptop.device().identity.peer_id();

    // The icon still offers the download: the peer went away since the last sync.
    laptop.shutdown();
    drop(laptop_view);
    drop(laptop);
    let track = rows(&phone_view)[0].id.clone();
    phone_view
        .commands
        .dispatch(crate::AppCommand::Files(crate::FileCommand::Download(
            crate::DownloadScope::Track(track),
        )))
        .unwrap();

    let runtime = tokio::runtime::Runtime::new().unwrap();
    let notice = runtime
        .block_on(async { tokio::time::timeout(Duration::from_secs(20), rx.recv()).await })
        .expect("a failed download notifies")
        .unwrap();
    assert!(notice.body.contains("Laptop"), "{}", notice.body);
    assert!(!notice.body.contains(&laptop_peer.0), "{}", notice.body);
    // The library modal says the same.
    wait_for(phone_view.views.downloads.updates.clone(), |downloads| {
        downloads.failures.last().is_some_and(|failure| {
            failure.reason.contains("Laptop") && !failure.reason.contains(&laptop_peer.0)
        })
    });
    // The failure also starts a sync, so the icon stops offering the
    // download without waiting for the next round (30 s; `wait_for` gives
    // up after 10 s).
    wait_for(phone_view.views.library_info.updates.clone(), |info| {
        info.devices.iter().any(|device| {
            device.name == "Laptop" && device.sync.reachability == crate::Reachability::Unreachable
        })
    });
}

#[test]
fn disabling_download_alerts_dismisses_them_and_survives_restart() {
    let dir = tempfile::tempdir().unwrap();
    let config = TapeAppConfig::new("notification-device", dir.path().join("device.db"));
    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
    let (dismissed, mut dismissals) = tokio::sync::mpsc::unbounded_channel();
    let services = TapeAppServices {
        notifications: Arc::new(Recorder(tx, Some(dismissed))),
        ..storage_services(dir.path(), None)
    };
    let app = open_app(config.clone(), services.clone());
    let view = app_with_library(&app);
    view.commands
        .dispatch(crate::AppCommand::Files(crate::FileCommand::Download(
            crate::DownloadScope::Library,
        )))
        .unwrap();
    let runtime = tokio::runtime::Runtime::new().unwrap();
    let notice = runtime
        .block_on(async { tokio::time::timeout(Duration::from_secs(2), rx.recv()).await })
        .unwrap()
        .unwrap();
    assert_eq!(notice.title, "Download failed");
    assert!(notice.body.contains("network"));
    let preferences = crate::NotificationPreferences {
        download_errors: false,
        now_playing: true,
    };
    for change in [
        DeviceSettingsChange::SetDownloadErrorNotifications(preferences.download_errors),
        DeviceSettingsChange::SetNowPlayingNotifications(preferences.now_playing),
    ] {
        view.commands
            .dispatch(crate::AppCommand::UpdateDeviceSettings(change))
            .unwrap();
    }
    wait_for(view.views.settings.updates.clone(), |settings| {
        settings.notifications == preferences
    });
    let dismissed = runtime
        .block_on(async { tokio::time::timeout(Duration::from_secs(2), dismissals.recv()).await })
        .unwrap()
        .unwrap();
    assert_eq!(dismissed, notice.id);
    app.shutdown();
    drop(view);
    drop(app);
    let reopened = open_app(config, services);
    let StateView::App(view) = reopened.view_state() else {
        panic!("expected library");
    };
    assert_eq!(view.views.settings.view.notifications, preferences);
    view.commands
        .dispatch(crate::AppCommand::Files(crate::FileCommand::Download(
            crate::DownloadScope::Library,
        )))
        .unwrap();
    wait_for(view.views.status.updates, |status| {
        status
            .last_error
            .as_ref()
            .is_some_and(|error| error.to_string().contains("downloading needs the network"))
    });
    assert!(
        runtime
            .block_on(async { tokio::time::timeout(Duration::from_millis(100), rx.recv()).await })
            .is_err()
    );
}

#[test]
fn system_rename_updates_library_info_and_membership_once() {
    use std::sync::Mutex;
    use tape_core::ops::OperationKind;

    struct NativeName(Mutex<Option<String>>);
    impl crate::DeviceNameProvider for NativeName {
        fn device_name(&self) -> Option<String> {
            self.0.lock().unwrap().clone()
        }
    }

    let dir = tempfile::tempdir().unwrap();
    let native = Arc::new(NativeName(Mutex::new(Some("Portable de Zoé".into()))));
    let app = open_app(
        TapeAppConfig::new("test-device", dir.path().join("tape.db")),
        TapeAppServices {
            device_name: native.clone(),
            ..storage_services(dir.path(), None)
        },
    );
    let view = app_with_library(&app);
    assert_eq!(view.views.library_info.view.device_name, "Portable de Zoé");
    let (_, crate::tape::TapeState::App(state)) = app.current_session_state() else {
        panic!("expected library");
    };
    wait_for(view.views.library_info.updates.clone(), |info| {
        info.devices
            .iter()
            .any(|device| device.this_device && device.platform == crate::DevicePlatform::current())
    });
    let runtime = tokio::runtime::Runtime::new().unwrap();
    let before = runtime
        .block_on(state.library.catalog.operations())
        .unwrap()
        .len();

    *native.0.lock().unwrap() = Some("Nouveau nom éè".into());
    view.commands
        .dispatch(crate::AppCommand::Devices(
            crate::DeviceCommand::RefreshDeviceName,
        ))
        .unwrap();
    let info = wait_for(view.views.library_info.updates, |info| {
        info.device_name == "Nouveau nom éè"
    });
    let own = info
        .devices
        .iter()
        .find(|device| device.this_device)
        .unwrap();
    assert_eq!(own.name, "Nouveau nom éè");
    assert_eq!(own.id, info.device_id);

    runtime.block_on(async {
        let operations = state.library.catalog.operations().await.unwrap();
        assert_eq!(operations.len(), before + 1);
        assert!(matches!(&operations.last().unwrap().kind,
            OperationKind::DescribeDevice { device, name, platform }
            if *device == state.library.device_id() && name == "Nouveau nom éè" && Some(*platform) == crate::DevicePlatform::current()));
        // Opening the modal again, or a temporarily unavailable native API,
        // must not announce another name or produce duplicate operations.
        crate::devices::refresh_name(&state).await.unwrap();
        *native.0.lock().unwrap() = None;
        crate::devices::refresh_name(&state).await.unwrap();
        assert_eq!(
            state.library.catalog.operations().await.unwrap().len(),
            before + 1
        );
        assert_eq!(
            state.device.store.device_name("").await.unwrap(),
            "Nouveau nom éè"
        );
    });
}

#[test]
fn fresh_native_name_replaces_saved_name_at_next_launch() {
    let dir = tempfile::tempdir().unwrap();
    let mut config = TapeAppConfig::new("test-device", dir.path().join("tape.db"));
    let saved_name = |app: &TapeApp| {
        let device = app.device();
        app.inner
            .runtime
            .block_on(device.store.device_name(""))
            .unwrap()
    };
    config.device_name = "Ancien iPhone".into();
    let app = open_app(config.clone(), TapeAppServices::default());
    assert_eq!(saved_name(&app), "Ancien iPhone");
    drop(app);
    config.device_name = "Nouvel iPhone".into();
    let app = open_app(config, TapeAppServices::default());
    assert_eq!(saved_name(&app), "Nouvel iPhone");
}

/// Open the app and wait until it has left `Loading`.
pub(crate) fn open_app(config: TapeAppConfig, services: TapeAppServices) -> TapeApp {
    let app = TapeApp::open_with_services(config, services).unwrap();
    wait_for(app.watch_session(), |session| {
        session.mode != TapeMode::Loading
    });
    app
}

impl TapeApp {
    /// The device of the onboarding or app state.
    pub(crate) fn device(&self) -> Arc<crate::device::Device> {
        match self.inner.state.current() {
            crate::tape::TapeState::Onboarding(state) => state.device,
            crate::tape::TapeState::App(state) => state.device.clone(),
            _ => panic!("no device in this state"),
        }
    }
}

pub(crate) fn open_test_app() -> (TempDir, TapeApp) {
    let dir = tempfile::tempdir().unwrap();
    let app = open_app(
        TapeAppConfig::new("test-device", dir.path().join("tape.db")),
        TapeAppServices::default(),
    );
    (dir, app)
}

/// Holds opening in `Loading`: the device's name is read just before the
/// first state is installed, and this one answers only once released.
struct NameGate {
    asked: std::sync::Mutex<std::sync::mpsc::Sender<()>>,
    released: std::sync::Mutex<std::sync::mpsc::Receiver<()>>,
}

impl NameGate {
    /// The gate, told when the name is first asked for; dropping the
    /// sender releases it for good.
    fn new() -> (
        Arc<Self>,
        std::sync::mpsc::Receiver<()>,
        std::sync::mpsc::Sender<()>,
    ) {
        let (asked, asked_rx) = std::sync::mpsc::channel();
        let (release, released) = std::sync::mpsc::channel();
        let gate = Arc::new(Self {
            asked: std::sync::Mutex::new(asked),
            released: std::sync::Mutex::new(released),
        });
        (gate, asked_rx, release)
    }
}

impl crate::DeviceNameProvider for NameGate {
    fn device_name(&self) -> Option<String> {
        let _ = self.asked.lock().unwrap().send(());
        let _ = self.released.lock().unwrap().recv();
        None
    }
}

#[test]
fn opening_returns_in_loading_then_shows_onboarding() {
    let dir = tempfile::tempdir().unwrap();
    let (gate, asked, release) = NameGate::new();
    let app = TapeApp::open_with_services(
        TapeAppConfig::new("test-device", dir.path().join("tape.db")),
        TapeAppServices {
            device_name: gate,
            ..TapeAppServices::default()
        },
    )
    .unwrap();
    let sessions = app.watch_session();
    assert!(matches!(app.view_state(), StateView::Loading));
    asked.recv_timeout(Duration::from_secs(10)).unwrap();
    assert_eq!(app.mode(), TapeMode::Loading);

    drop(release);
    wait_for(sessions, |session| session.mode == TapeMode::Onboarding);
    assert!(matches!(app.view_state(), StateView::Onboarding(_)));
}

/// The first thing shown of a library is what it holds, not an empty view
/// waiting for the projections.
#[test]
fn opening_shows_the_library_with_its_content() {
    let dir = tempfile::tempdir().unwrap();
    let album = music(dir.path(), SIMPLE);
    let app = open_with_storage(dir.path());
    let view = app_with_library(&app);
    import(&view, &album, |import| import.imported == 2);
    app.shutdown();
    drop(view);
    drop(app);

    let (gate, asked, release) = NameGate::new();
    let app = TapeApp::open_with_services(
        TapeAppConfig::new("test-device", dir.path().join("tape.db")),
        TapeAppServices {
            device_name: gate,
            ..storage_services(dir.path(), None)
        },
    )
    .unwrap();
    let sessions = app.watch_session();
    asked.recv_timeout(Duration::from_secs(10)).unwrap();
    assert_eq!(app.mode(), TapeMode::Loading);

    drop(release);
    wait_for(sessions, |session| session.mode == TapeMode::App);
    let StateView::App(view) = app.view_state() else {
        panic!("expected the library");
    };
    // The tests show the tracks: the library opens on them.
    let crate::CatalogViewModel::Tracks(tracks) = &view.views.catalog.view else {
        panic!("a library opens on the listing it last showed");
    };
    assert_eq!(tracks.window.metadata.total_count, 2);
    assert_eq!(view.views.tags.view.library_files.tracks, 2);
}

/// An app with a home page opens its library on it.
#[test]
fn a_library_opens_on_the_home_page_when_the_app_has_one() {
    let dir = tempfile::tempdir().unwrap();
    let app = open_with_storage(dir.path());
    drop(app_with_library(&app));
    app.shutdown();
    drop(app);

    let mut config = TapeAppConfig::new("test-device", dir.path().join("tape.db"));
    config.opens_on_home = true;
    let app = TapeApp::open_with_services(config, storage_services(dir.path(), None)).unwrap();
    wait_for(app.watch_session(), |session| session.mode == TapeMode::App);
    let StateView::App(view) = app.view_state() else {
        panic!("expected the library");
    };
    assert!(matches!(
        view.views.catalog.view,
        crate::CatalogViewModel::Home(_)
    ));
    assert_eq!(view.views.tags.view.request, RequestType::Home);
}

#[test]
fn home_replaces_a_tag_listing_and_returns_directly_to_it() {
    use crate::{CatalogCommand, CatalogViewModel};
    let dir = tempfile::tempdir().unwrap();
    let app = open_with_storage(dir.path());
    let view = app_with_library(&app);
    let (album, _) = two_albums(&app, &view);
    dispatch(
        &view,
        crate::AppCommand::Tags(crate::TagCommand::CreateTag {
            name: "mix".to_owned(),
            with: None,
        }),
    );
    let tag = wait_for(view.views.tags.updates.clone(), |tags| tags.tags.len() == 1).tags[0]
        .id
        .clone();
    let selected = Some(vec![tag.clone()]);
    catalog_command(&view, tag_view(&view, selected.clone()));
    let tags = view.views.tags.updates.clone();
    wait_for(tags.clone(), |tags| {
        tags.request.selected_tags() == selected.as_deref()
    });

    let mut catalog = view.views.catalog.updates.clone();
    catalog_command(&view, CatalogCommand::Show(RequestType::Home));
    let home = wait_for(catalog.clone(), |shown| {
        matches!(shown, CatalogViewModel::Home(_))
    });
    assert!(matches!(&home, CatalogViewModel::Home(home) if !home.library_is_empty));
    assert!(home.listing().is_none());
    let home_tags = wait_for(tags, |tags| tags.request == RequestType::Home);
    assert!(home_tags.request.selected_tags().is_none());

    // A page opened beside the listing leaves it as it is.
    open_album(&view, &album);
    close_top(&view, crate::StackId::Desktop);
    wait_for(view.views.navigation.updates.clone(), |navigation| {
        navigation.top().is_none()
    });
    assert!(matches!(
        *catalog.borrow_and_update(),
        CatalogViewModel::Home(_)
    ));

    catalog_command(&view, tag_view(&view, selected.clone()));
    app.inner.runtime.block_on(async {
        tokio::time::timeout(Duration::from_secs(10), catalog.changed())
            .await
            .expect("timed out waiting for the catalog to leave Home")
            .unwrap();
    });
    let shown = catalog.borrow();
    assert!(matches!(*shown, CatalogViewModel::Tracks(_)));
    assert_eq!(
        shown.listing().unwrap().request.selected_tags(),
        selected.as_deref()
    );
}

#[test]
fn playing_an_album_refreshes_the_shown_home_view() {
    use crate::{CatalogCommand, CatalogViewModel, PlayedItem};
    let dir = tempfile::tempdir().unwrap();
    let app = open_with_storage(dir.path());
    let view = app_with_library(&app);
    let (album, _) = two_albums(&app, &view);
    let catalog = view.views.catalog.updates.clone();
    catalog_command(&view, CatalogCommand::Show(RequestType::Home));
    let version = wait_for(catalog.clone(), |shown| {
        matches!(shown, CatalogViewModel::Home(_))
    })
    .version();

    dispatch(
        &view,
        crate::AppCommand::Playback(crate::PlaybackCommand::PlayCollection(
            crate::Page::Album(album.clone()),
            crate::Order::Canonic,
        )),
    );
    let refreshed = wait_for(catalog, |shown| {
        matches!(shown, CatalogViewModel::Home(home) if home.played.iter().any(|played|
            matches!(&played.item, PlayedItem::Album(row) if row.id == album)))
    });
    assert_eq!(refreshed.version(), version);
}

#[test]
fn a_device_database_that_cannot_be_opened_is_an_error() {
    let dir = tempfile::tempdir().unwrap();
    // Its folder would be a file.
    let file = dir.path().join("file");
    std::fs::write(&file, b"").unwrap();
    let app = TapeApp::open(TapeAppConfig::new("test-device", file.join("tape.db"))).unwrap();
    wait_for(app.watch_session(), |session| {
        session.mode != TapeMode::Loading
    });
    let StateView::Error(message) = app.view_state() else {
        panic!("expected an error");
    };
    assert!(message.contains("config store"), "{message}");
}

#[test]
fn quitting_while_loading_is_prompt_and_installs_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let (gate, asked, release) = NameGate::new();
    let app = TapeApp::open_with_services(
        TapeAppConfig::new("test-device", dir.path().join("tape.db")),
        TapeAppServices {
            device_name: gate,
            ..TapeAppServices::default()
        },
    )
    .unwrap();
    let mut sessions = app.watch_session();
    // Opening is about to install onboarding.
    asked.recv_timeout(Duration::from_secs(10)).unwrap();

    let quitting = std::time::Instant::now();
    app.shutdown();
    assert!(quitting.elapsed() < Duration::from_secs(1));

    drop(release);
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_time()
        .build()
        .unwrap();
    let changed = runtime
        .block_on(async { tokio::time::timeout(Duration::from_secs(1), sessions.changed()).await });
    assert!(changed.is_err(), "a state was installed after quitting");
    assert_eq!(app.mode(), TapeMode::Loading);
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
    let StateView::Onboarding(onboarding) = app.view_state() else {
        panic!("a fresh app should start in onboarding mode");
    };

    // The caller only enqueues; the failure is not returned here...
    onboarding
        .commands
        .dispatch(OnboardingCommand::CreateLibrary {
            name: "   ".to_owned(),
        })
        .unwrap();

    // ...but is published by the controller task into the mode's status.
    let status = wait_for(
        onboarding.views.status.updates,
        |status: &StatusViewModel| status.last_error.is_some(),
    );
    assert_eq!(
        status.last_error.as_ref().map(ToString::to_string),
        Some("library name cannot be empty".to_owned())
    );
}

#[test]
fn state_transitions_are_observable_from_another_thread() {
    let (_dir, app) = open_test_app();
    let sessions = app.watch_session();
    let initial = app.session();
    assert_eq!(initial.mode, TapeMode::Onboarding);

    // A transition made by background work (here: another thread) must wake
    // subscribers without anything else having to happen in the UI.
    let background = app.clone();
    std::thread::spawn(move || background.enter_onboarding(background.device()))
        .join()
        .unwrap();

    let next = wait_for(sessions, |session| session.generation > initial.generation);
    // Same mode, new session: a frontend must still rebuild its subscriptions.
    assert_eq!(next.mode, TapeMode::Onboarding);
    assert!(matches!(app.view_state(), StateView::Onboarding(_)));
}

#[test]
fn commands_from_a_previous_session_are_rejected_even_in_the_same_mode() {
    let (_dir, app) = open_test_app();
    let StateView::Onboarding(old) = app.view_state() else {
        panic!("a fresh app should start in onboarding mode");
    };

    app.enter_onboarding(app.device());

    let error = old
        .commands
        .dispatch(OnboardingCommand::CreateLibrary {
            name: "   ".to_owned(),
        })
        .unwrap_err();
    assert!(error.to_string().contains("no longer valid"), "{error}");

    let StateView::Onboarding(current) = app.view_state() else {
        panic!("expected onboarding mode");
    };
    current
        .commands
        .dispatch(OnboardingCommand::CreateLibrary {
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
        self.root
            .join(kind)
            .join(blob_id.to_text().replace(':', "_"))
    }
}

impl LibraryStorageService for TempLibraryStorage {
    fn artwork_thumbnail_specs(&self) -> Vec<ArtworkThumbnailSpec> {
        Vec::new()
    }

    fn watched_folders(&self) -> Vec<PathBuf> {
        vec![self.root.clone()]
    }

    fn audio_path(&self, blob_id: &BlobId, _file_extension: Option<&str>) -> PathBuf {
        self.path("audio", blob_id)
    }

    fn artwork_original_path(&self, blob_id: &BlobId, _file_extension: Option<&str>) -> PathBuf {
        self.path("artwork", blob_id)
    }

    fn artwork_thumbnail_path(&self, blob_id: &BlobId, _spec: ArtworkThumbnailSpec) -> PathBuf {
        self.path("thumbs", blob_id)
    }
}

/// The desktop's importer: `tape-import-export`, counting the files it prepares
/// and the waveforms it decodes.
#[derive(Default)]
struct TestImporter {
    prepared: std::sync::atomic::AtomicUsize,
    waveforms: std::sync::atomic::AtomicUsize,
}

impl crate::Importer for TestImporter {
    fn scan(&self, roots: &[PathBuf]) -> Result<crate::ImportPlan, crate::ImportError> {
        tape_import_export::scan(roots)
    }

    fn export(
        &self,
        folder: &Path,
        tracks: Vec<crate::ExportTrack>,
        playlists: Vec<crate::ExportPlaylist>,
        artists: Vec<crate::ExportArtist>,
        layout: crate::ExportLayout,
        progress: &dyn Fn(crate::ExportProgress),
    ) -> Result<crate::ExportReport, crate::ImportError> {
        tape_import_export::export(folder, tracks, playlists, artists, layout, progress)
    }

    fn export_track(
        &self,
        audio: &Path,
        folder: &Path,
        stem: &str,
        tags: &tape_core::import::ExportTags,
    ) -> Result<PathBuf, crate::ImportError> {
        tape_import_export::export_track(audio, folder, stem, tags)
    }

    fn prepare(
        &self,
        source: &crate::Source,
        scratch: &Path,
    ) -> Result<crate::Prepared, crate::ImportError> {
        self.prepared
            .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        tape_import_export::prepare(source, scratch)
    }

    fn measure_loudness(&self, path: &Path) -> std::io::Result<Option<tape_core::Loudness>> {
        tape_import_export::measure(path)
    }

    fn waveform(&self, path: &Path, bars: usize) -> std::io::Result<Option<Vec<u8>>> {
        let result = tape_import_export::waveform(path, bars);
        self.waveforms
            .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        result
    }
}

fn storage_services(dir: &Path, importer: Option<Arc<TestImporter>>) -> TapeAppServices {
    TapeAppServices {
        library_storage: Arc::new(TempLibraryStorage {
            root: dir.join("files"),
        }),
        importer: importer.map(|importer| importer as Arc<dyn crate::Importer>),
        ..TapeAppServices::default()
    }
}

fn open_with_storage(dir: &Path) -> TapeApp {
    open_with_importer(dir, Arc::default())
}

#[test]
fn tag_description_and_image_commands() {
    use crate::{AppCommand, TagCommand};
    let dir = tempfile::tempdir().unwrap();
    let app = open_with_storage(dir.path());
    let view = app_with_library(&app);
    dispatch(
        &view,
        AppCommand::Tags(TagCommand::CreateTag {
            name: "Night".into(),
            with: None,
        }),
    );
    let tags = wait_for(view.views.tags.updates.clone(), |tags| tags.tags.len() == 1);
    let id = tags.tags[0].id.clone();
    let state = app.app_state().unwrap();
    app.inner.runtime.block_on(async {
        let set = |description| TagCommand::SetDescription {
            tag_id: id.clone(),
            description,
        };
        crate::catalog::tags::handle(&app, &state, set(Some("  Night\n\t music  ".into())))
            .await
            .unwrap();
        assert_eq!(
            state
                .library
                .catalog
                .tag(&id)
                .await
                .unwrap()
                .unwrap()
                .description
                .as_deref(),
            Some("Night music")
        );
        let before = state.library.catalog.clock().await.unwrap();
        crate::catalog::tags::handle(&app, &state, set(Some("Night music".into())))
            .await
            .unwrap();
        assert_eq!(state.library.catalog.clock().await.unwrap(), before);
        crate::catalog::tags::handle(&app, &state, set(Some("é".repeat(240))))
            .await
            .unwrap();
        assert!(matches!(
            crate::catalog::tags::handle(&app, &state, set(Some("é".repeat(241)))).await,
            Err(crate::AppError::Invalid(_))
        ));
        let rename = |name: String| TagCommand::RenameTag {
            tag_id: id.clone(),
            name,
        };
        crate::catalog::tags::handle(&app, &state, rename(format!(" {} ", "é".repeat(64))))
            .await
            .unwrap();
        assert!(matches!(
            crate::catalog::tags::handle(&app, &state, rename("é".repeat(65))).await,
            Err(crate::AppError::Invalid(_))
        ));
        crate::catalog::tags::handle(&app, &state, set(Some("\n\t ".into())))
            .await
            .unwrap();
        assert!(
            state
                .library
                .catalog
                .tag(&id)
                .await
                .unwrap()
                .unwrap()
                .description
                .is_none()
        );
        let image = dir.path().join("cover.png");
        image::RgbImage::from_pixel(10, 10, image::Rgb([40, 60, 80]))
            .save(&image)
            .unwrap();
        crate::catalog::tags::handle(
            &app,
            &state,
            TagCommand::SetImage {
                tag_id: id.clone(),
                image: Some(image.clone()),
            },
        )
        .await
        .unwrap();
        let tag = state.library.catalog.tag(&id).await.unwrap().unwrap();
        let (blob, _) = tag.image;
        assert!(state.library.files.locate(blob).await.unwrap().is_some());
        let shown = crate::catalog::tags::tags_view(&state.library)
            .await
            .unwrap();
        let artwork = shown.tags[0].artwork.as_ref().unwrap();
        assert!(artwork.path(64).unwrap().exists());
        let before = state.library.catalog.clock().await.unwrap();
        crate::catalog::tags::handle(
            &app,
            &state,
            TagCommand::SetImage {
                tag_id: id.clone(),
                image: Some(image),
            },
        )
        .await
        .unwrap();
        assert_eq!(state.library.catalog.clock().await.unwrap(), before);
        crate::catalog::tags::handle(
            &app,
            &state,
            TagCommand::SetImage {
                tag_id: id.clone(),
                image: None,
            },
        )
        .await
        .unwrap();
        // None is a new generated picture, a PNG of its own placed on the device.
        let generated = state
            .library
            .catalog
            .tag(&id)
            .await
            .unwrap()
            .unwrap()
            .image
            .0;
        assert_ne!(generated, blob);
        assert!(
            state
                .library
                .files
                .locate(generated)
                .await
                .unwrap()
                .is_some()
        );
    });
}

/// A phone has no importer, and still sets a tag's picture.
#[test]
fn a_tag_image_needs_no_importer() {
    let dir = tempfile::tempdir().unwrap();
    let app = open_app(
        TapeAppConfig::new("test", dir.path().join("tape.db")),
        storage_services(dir.path(), None),
    );
    let view = app_with_library(&app);
    dispatch(
        &view,
        crate::AppCommand::Tags(crate::TagCommand::CreateTag {
            name: "Tag".into(),
            with: None,
        }),
    );
    let tags = wait_for(view.views.tags.updates.clone(), |tags| tags.tags.len() == 1);
    let picture = dir.path().join("image.png");
    image::RgbImage::new(3, 2).save(&picture).unwrap();
    dispatch(
        &view,
        crate::AppCommand::Tags(crate::TagCommand::SetImage {
            tag_id: tags.tags[0].id.clone(),
            image: Some(picture),
        }),
    );
    let tags = wait_for(view.views.tags.updates.clone(), |tags| {
        tags.tags[0].artwork.as_ref().is_some_and(|artwork| {
            artwork.size
                == crate::ImageSize {
                    width: 3,
                    height: 2,
                }
        })
    });
    assert!(
        tags.tags[0]
            .artwork
            .as_ref()
            .and_then(|artwork| artwork.path(64))
            .is_some_and(|path| path.exists())
    );
    // The device stored the image's size when it placed the file.
    assert_eq!(
        tags.tags[0].artwork.as_ref().map(|artwork| artwork.size),
        Some(crate::ImageSize {
            width: 3,
            height: 2
        })
    );
}

fn open_with_importer(dir: &Path, importer: Arc<TestImporter>) -> TapeApp {
    open_app(
        TapeAppConfig::new("test-device", dir.join("tape.db")),
        storage_services(dir, Some(importer)),
    )
}

#[test]
fn created_library_and_reopened_library_enter_the_app_the_same_way() {
    let dir = tempfile::tempdir().unwrap();

    let app = open_with_storage(dir.path());
    let sessions = app.watch_session();
    let StateView::Onboarding(onboarding) = app.view_state() else {
        panic!("a fresh app should start in onboarding mode");
    };
    onboarding
        .commands
        .dispatch(OnboardingCommand::CreateLibrary {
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
    assert_ne!(
        reopened_view.views.catalog.view.version(),
        created.views.catalog.view.version()
    );
    let mut reopened_catalog = reopened_view.views.catalog.view.clone();
    if let crate::CatalogViewModel::Albums(albums) = &mut reopened_catalog {
        albums.window.metadata.version = created.views.catalog.view.version();
    }
    assert_eq!(reopened_catalog, created.views.catalog.view);
    assert_eq!(reopened_view.views.tags.view, created.views.tags.view);
}

/// A folder of `files` from `tape-import-export`'s fixtures (one second of sine
/// in each format, without tags: each is named after its file), in `dir`.
fn music(dir: &Path, files: &[&str]) -> PathBuf {
    let fixtures =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../media/import-export/tests/fixtures");
    let music = dir.join("music");
    std::fs::create_dir_all(&music).unwrap();
    for file in files {
        std::fs::copy(fixtures.join(file), music.join(file)).unwrap();
    }
    music
}

/// Two tracks.
const SIMPLE: &[&str] = &["sine.flac", "sine.mp3"];
/// Four tracks.
const ALBUM: &[&str] = &["sine.flac", "sine.mp3", "sine.wav", "sine.m4a"];

/// A fresh app with a library, in the app.
fn app_with_library(app: &TapeApp) -> AppCommandView {
    let sessions = app.watch_session();
    let StateView::Onboarding(onboarding) = app.view_state() else {
        panic!("a fresh app should start in onboarding mode");
    };
    onboarding
        .commands
        .dispatch(OnboardingCommand::CreateLibrary {
            name: "Music".to_owned(),
        })
        .unwrap();
    wait_for(sessions, |session| session.mode == TapeMode::App);
    app_view(app)
}

/// Import `folder` and wait for the end of the import that `done` tells
/// apart from the previous ones.
fn import(
    view: &AppCommandView,
    folder: &Path,
    mut done: impl FnMut(&crate::ImportProgressViewModel) -> bool,
) -> crate::ImportProgressViewModel {
    view.commands
        .dispatch(crate::AppCommand::Imports(
            crate::ImportCommand::ImportPaths(vec![folder.to_owned()]),
        ))
        .unwrap();
    wait_for(view.views.status.updates.clone(), |status| {
        status.import.as_ref().is_some_and(|import| {
            import.phase == crate::ImportProgressPhase::Finished && done(import)
        })
    })
    .import
    .unwrap()
}

/// What `Playback` reads the library of `app` through.
fn library_tracks(app: &TapeApp) -> crate::playback::source::LibraryTracks {
    let (_, crate::tape::TapeState::App(state)) = app.current_session_state() else {
        panic!("expected the app");
    };
    crate::playback::source::LibraryTracks {
        library: state.library.clone(),
        settings: state.device.settings.clone(),
    }
}

fn track_id(id: &tape_core::TrackId) -> tape_core::ops::TrackId {
    tape_core::ops::TrackId::try_from(id).unwrap()
}

fn track_rows(catalog: &crate::CatalogViewModel) -> Vec<crate::TrackRowViewModel> {
    match catalog {
        crate::CatalogViewModel::Tracks(view) => view.window.rows.to_vec(),
        _ => Vec::new(),
    }
}

/// The local path of the first track row, once the catalog shows `count`.
fn first_local_row(view: &AppCommandView, count: usize) -> (crate::TrackRowViewModel, PathBuf) {
    view.commands
        .dispatch(crate::AppCommand::Catalog(
            crate::CatalogCommand::RefreshLibrary,
        ))
        .unwrap();
    let catalog = wait_for(view.views.catalog.updates.clone(), |catalog| {
        track_rows(catalog).len() == count
    });
    let row = track_rows(&catalog).remove(0);
    let crate::FileStatus::Local(path) = row.file.clone() else {
        panic!("an imported track is local: {:?}", row.file);
    };
    (row, path)
}

/// The app's folders are watched (`files::watch`): a file deleted is shown
/// missing without the view being asked again.
#[test]
fn a_file_deleted_is_shown_missing_without_a_refresh() {
    let dir = tempfile::tempdir().unwrap();
    let music = music(dir.path(), SIMPLE);
    let app = open_with_storage(&dir.path().join("app"));
    let view = app_with_library(&app);
    import(&view, &music, |import| import.imported == 2);
    let (row, path) = first_local_row(&view, 2);

    std::fs::remove_file(&path).unwrap();
    wait_for(view.views.catalog.updates.clone(), |catalog| {
        track_rows(catalog)
            .iter()
            .any(|shown| shown.id == row.id && shown.file == crate::FileStatus::Missing)
    });
}

/// A file deleted while the app was closed is found when it opens.
#[test]
fn a_file_deleted_while_closed_is_missing_when_the_app_opens() {
    let dir = tempfile::tempdir().unwrap();
    let music = music(dir.path(), SIMPLE);
    let app_dir = dir.path().join("app");
    let app = open_with_storage(&app_dir);
    let view = app_with_library(&app);
    import(&view, &music, |import| import.imported == 2);
    let (row, path) = first_local_row(&view, 2);
    app.shutdown();
    drop(view);
    drop(app);

    std::fs::remove_file(&path).unwrap();
    let app = open_with_storage(&app_dir);
    let sessions = app.watch_session();
    wait_for(sessions, |session| session.mode == TapeMode::App);
    let view = app_view(&app);
    wait_for(view.views.catalog.updates.clone(), |catalog| {
        let rows = track_rows(catalog);
        rows.len() == 2
            && rows
                .iter()
                .any(|shown| shown.id == row.id && shown.file == crate::FileStatus::Missing)
    });
}

/// docs/decisions/0005-downloads.md, section 3: a file deleted behind the
/// app's back is reported missing, and a file put back is trusted again
/// only once hashed.
#[test]
fn a_file_that_disappears_is_missing_until_it_comes_back_unchanged() {
    let dir = tempfile::tempdir().unwrap();
    let music = music(dir.path(), SIMPLE);
    let app = open_with_storage(&dir.path().join("app"));
    let view = app_with_library(&app);
    import(&view, &music, |import| import.imported == 2);
    view.commands
        .dispatch(crate::AppCommand::Catalog(
            crate::CatalogCommand::RefreshLibrary,
        ))
        .unwrap();
    let catalog = wait_for(view.views.catalog.updates.clone(), |catalog| {
        track_rows(catalog).len() == 2
    });
    let row = track_rows(&catalog).remove(0);
    let crate::FileStatus::Local(path) = row.file.clone() else {
        panic!("an imported track is local: {:?}", row.file);
    };
    let bytes = std::fs::read(&path).unwrap();
    let source = library_tracks(&app);
    let playable = || {
        app.inner
            .runtime
            .block_on(source.item(track_id(&row.id)))
            .is_some()
    };
    let shown = |expected: fn(&crate::FileStatus) -> bool| {
        view.commands
            .dispatch(crate::AppCommand::Catalog(
                crate::CatalogCommand::RefreshLibrary,
            ))
            .unwrap();
        wait_for(view.views.catalog.updates.clone(), |catalog| {
            track_rows(catalog)
                .iter()
                .find(|shown| shown.id == row.id)
                .is_some_and(|shown| expected(&shown.file))
        });
    };

    std::fs::remove_file(&path).unwrap();
    shown(|availability| matches!(availability, crate::FileStatus::Missing));
    assert!(!playable());
    // Something else at its place: not taken for it.
    std::fs::write(&path, b"another file").unwrap();
    assert!(!playable());
    shown(|availability| matches!(availability, crate::FileStatus::Missing));
    // The same file back: hashed when looked for, then local again.
    std::fs::write(&path, &bytes).unwrap();
    assert!(playable());
    shown(|availability| matches!(availability, crate::FileStatus::Local(_)));
}

/// Import, tag, re-import and reopen through the app, on the real catalog.
#[test]
fn telemetry_counts_the_library() {
    let dir = tempfile::tempdir().unwrap();
    let simple = music(dir.path(), SIMPLE);
    let app = open_with_storage(dir.path());
    let view = app_with_library(&app);
    import(&view, &simple, |import| import.imported == 2);
    wait_for(view.views.library_info.updates.clone(), |info| {
        info.devices.len() == 1
    });
    let runtime = &app.inner.runtime;

    let preview = || {
        let json = runtime
            .block_on(app.telemetry_preview(crate::TelemetryClient::default()))
            .unwrap();
        serde_json::from_str::<serde_json::Value>(&json).unwrap()
    };
    let ping = preview();
    crate::telemetry::tests::assert_endpoint_fields(&ping);
    assert_eq!(ping["kind"], "startup");
    assert_eq!(
        (ping["tracks"].as_u64(), ping["local_tracks"].as_u64()),
        (Some(2), Some(2))
    );
    assert!(ping["local_bytes"].as_u64().unwrap() > 0);
    assert_eq!(ping["library_bytes"], ping["local_bytes"]);
    let operations = runtime
        .block_on(library_catalog(&app).operations())
        .unwrap();
    assert_eq!(ping["operations"].as_u64(), Some(operations.len() as u64));
    assert_eq!(
        (ping["devices"].as_u64(), ping["libraries"].as_u64()),
        (Some(1), Some(1))
    );
    assert_eq!(ping["auto_download_library"], false);
    assert_eq!(ping["auto_download_tags"], 0);
    assert!(ping["disk_free_bytes"].as_u64().unwrap() <= ping["disk_bytes"].as_u64().unwrap());
    assert_eq!(
        ping["library"].as_str(),
        Some(crate::telemetry::library_hash(&view.views.library_info.view.library_id).as_str())
    );
    // Drawn once, then kept.
    assert_eq!(preview()["install_id"], ping["install_id"]);
}

#[test]
fn imported_tracks_can_be_tagged_and_survive_a_reopen() {
    let dir = tempfile::tempdir().unwrap();
    let album = music(dir.path(), ALBUM);
    let app = open_with_storage(dir.path());
    let view = app_with_library(&app);

    let done = import(&view, &album, |import| import.imported == 4);
    assert_eq!((done.done, done.total, done.failed), (4, Some(4), 0));
    let catalog = wait_for(view.views.catalog.updates.clone(), |catalog| {
        track_rows(catalog).len() == 4
    });
    let rows = track_rows(&catalog);
    let imported = rows.len();

    let first = rows[0].id.clone();
    view.commands
        .dispatch(crate::AppCommand::Tags(crate::TagCommand::CreateTag {
            name: "favourite".to_owned(),
            with: Some(crate::NewTagContent::Track(first.clone())),
        }))
        .unwrap();
    let tags = wait_for(view.views.tags.updates.clone(), |tags| tags.tags.len() == 1);
    assert_eq!(tags.tags[0].name, "favourite");
    let catalog = view.views.catalog.updates.borrow().clone();

    // A menu reads the tags of its track, and sees them change.
    view.commands
        .dispatch(crate::AppCommand::Tags(crate::TagCommand::LoadTrackTags(
            first.clone(),
        )))
        .unwrap();
    let shown = wait_for(view.views.track_tags.updates.clone(), |shown| {
        shown.track_id.as_ref() == Some(&first)
    });
    assert_eq!(shown.tag_ids, vec![tags.tags[0].id.clone()]);
    view.commands
        .dispatch(crate::AppCommand::Tags(crate::TagCommand::ToggleTrackTag {
            track_id: first.clone(),
            tag_id: tags.tags[0].id.clone(),
        }))
        .unwrap();
    wait_for(view.views.track_tags.updates.clone(), |shown| {
        shown.tag_ids.is_empty()
    });

    // The same files again: nothing new.
    let again = import(&view, &album, |import| import.already_there == 4);
    assert_eq!(again.imported, 0);
    view.commands
        .dispatch(crate::AppCommand::Catalog(
            crate::CatalogCommand::RefreshLibrary,
        ))
        .unwrap();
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
    assert!(matches!(
        again.views.catalog.view,
        crate::CatalogViewModel::Tracks(_)
    ));
    show_tracks(&again);
    let reopened = wait_for(again.views.catalog.updates.clone(), |catalog| {
        track_rows(catalog).len() == imported
    });
    let reopened_rows = track_rows(&reopened);
    assert_eq!(reopened_rows.len(), imported);
    assert_eq!(reopened_rows, track_rows(&catalog));
}

pub(crate) fn open_networked(dir: &Path, name: &str) -> TapeApp {
    open_networked_with(dir, name, None)
}

fn open_networked_notifying(
    dir: &Path,
    name: &str,
    notifications: Arc<dyn crate::Notifications>,
) -> TapeApp {
    open_networked_services(dir, name, None, notifications)
}

fn open_networked_with(
    dir: &Path,
    name: &str,
    discovery: Option<tape_network::discovery::DiscoveryConfig>,
) -> TapeApp {
    open_networked_services(
        dir,
        name,
        discovery,
        Arc::new(tape_notifications::Unavailable),
    )
}

fn open_networked_services(
    dir: &Path,
    name: &str,
    discovery: Option<tape_network::discovery::DiscoveryConfig>,
    notifications: Arc<dyn crate::Notifications>,
) -> TapeApp {
    open_networked_app(
        dir,
        name,
        discovery,
        TapeAppServices {
            notifications,
            ..storage_services(dir, Some(Arc::default()))
        },
    )
}

/// A simulated machine with these services (its name is set here).
fn open_networked_app(
    dir: &Path,
    name: &str,
    discovery: Option<tape_network::discovery::DiscoveryConfig>,
    services: TapeAppServices,
) -> TapeApp {
    let mut config = TapeAppConfig::new(format!("machine of {name}"), dir.join("tape.db"));
    config.device_name = name.to_owned();
    config.sync = true;
    config.discovery = discovery;
    // Each simulated machine has its own native name, not this test host's.
    struct FixedName(String);
    impl crate::DeviceNameProvider for FixedName {
        fn device_name(&self) -> Option<String> {
            Some(self.0.clone())
        }
    }
    open_app(
        config,
        TapeAppServices {
            device_name: Arc::new(FixedName(name.to_owned())),
            ..services
        },
    )
}

type AppCommandView = crate::CommandView<crate::AppCommand, crate::AppView>;

fn app_view(app: &TapeApp) -> AppCommandView {
    let StateView::App(view) = app.view_state() else {
        panic!("expected the app");
    };
    show_tracks(&view);
    view
}

/// The catalog opens grouped by albums; these tests read track rows.
fn show_tracks(view: &AppCommandView) {
    view.commands
        .dispatch(crate::AppCommand::Catalog(full_library(
            GroupBy::Track,
            false,
        )))
        .unwrap();
}

/// The laptop creates the library "Music" with the tag "jazz", shows a code,
/// and the phone joins with it, until the phone has the tag.
pub(crate) fn create_and_join(
    laptop: &TapeApp,
    phone: &TapeApp,
) -> (AppCommandView, AppCommandView) {
    let sessions = laptop.watch_session();
    let StateView::Onboarding(onboarding) = laptop.view_state() else {
        panic!("a fresh app starts in onboarding mode");
    };
    onboarding
        .commands
        .dispatch(OnboardingCommand::CreateLibrary {
            name: "Music".to_owned(),
        })
        .unwrap();
    wait_for(sessions, |session| session.mode == TapeMode::App);
    let laptop_view = app_view(laptop);
    laptop_view
        .commands
        .dispatch(crate::AppCommand::Tags(crate::TagCommand::CreateTag {
            name: "jazz".to_owned(),
            with: None,
        }))
        .unwrap();
    wait_for(laptop_view.views.tags.updates.clone(), |tags| {
        tag_names(tags) == ["jazz"]
    });
    let phone_view = invite_and_join(laptop, &laptop_view, phone);

    // The first sync brings the library.
    wait_for(phone_view.views.tags.updates.clone(), |tags| {
        tag_names(tags) == ["jazz"]
    });
    (laptop_view, phone_view)
}

/// The laptop invites; the phone, in onboarding mode, joins and is done
/// with the onboarding screens.
fn invite_and_join(
    laptop: &TapeApp,
    laptop_view: &AppCommandView,
    phone: &TapeApp,
) -> AppCommandView {
    let (code, port) = invite(laptop, laptop_view);
    let phone_sessions = phone.watch_session();
    join_in_onboarding(phone, &code, port, true);
    wait_for(phone_sessions, |session| session.mode == TapeMode::App);
    app_view(phone)
}

/// The laptop shows a pairing code, and the port it listens on.
fn invite(
    laptop: &TapeApp,
    laptop_view: &AppCommandView,
) -> (tape_network::pairing_code::PairingCode, u16) {
    use tape_network::pairing_code::PairingCode;

    laptop_view
        .commands
        .dispatch(crate::AppCommand::Devices(
            crate::DeviceCommand::InviteDevice,
        ))
        .unwrap();
    let info = wait_for(laptop_view.views.library_info.updates.clone(), |info| {
        info.invitation_code.is_some()
    });
    let code = PairingCode::parse(info.invitation_code.as_deref().unwrap()).unwrap();

    // A phone's code carries the laptop's LAN address; tests reach the
    // laptop on localhost instead.
    let port = laptop
        .device()
        .network
        .as_ref()
        .unwrap()
        .lan
        .local_addr()
        .port();
    assert_eq!(code.port(), port);
    (code, port)
}

type OnboardingCommandView = crate::CommandView<OnboardingCommand, crate::OnboardingView>;

/// The phone, in onboarding mode, pairs with the laptop (reached on
/// localhost: its code carries its LAN address). Its first sync goes on in
/// onboarding.
/// `finished`: the onboarding screens are finished before joining, so
/// before the first sync is done.
fn join_in_onboarding(
    phone: &TapeApp,
    code: &tape_network::pairing_code::PairingCode,
    port: u16,
    finished: bool,
) -> OnboardingCommandView {
    let (_, crate::tape::TapeState::Onboarding(state)) = phone.current_session_state() else {
        panic!("a fresh app starts in onboarding mode");
    };
    if finished {
        state.finish();
    }
    phone
        .inner
        .runtime
        .block_on(crate::controller::join_at(
            phone,
            &state,
            code,
            std::net::SocketAddr::from(([127, 0, 0, 1], port)),
        ))
        .unwrap();
    let StateView::Onboarding(view) = phone.view_state() else {
        panic!("pairing stays in onboarding mode");
    };
    view
}

fn library_catalog(app: &TapeApp) -> tape_catalog::Catalog {
    let (_, crate::tape::TapeState::App(state)) = app.current_session_state() else {
        panic!("expected the app");
    };
    state.library.catalog.clone()
}

fn members(info: &crate::LibraryInfoViewModel) -> Vec<String> {
    let mut names: Vec<String> = info.devices.iter().map(|d| d.name.clone()).collect();
    names.sort();
    names
}

fn tag_names(tags: &crate::TagsViewModel) -> Vec<String> {
    let mut names: Vec<String> = tags.tags.iter().map(|tag| tag.name.clone()).collect();
    names.sort();
    names
}

/// Two apps on this machine: the laptop creates a library and shows a code,
/// the phone joins with it, and edits then flow both ways on their own.
#[test]
fn a_device_joins_with_the_code_and_edits_flow_both_ways() {
    use crate::tape::TapeState;

    let laptop_dir = tempfile::tempdir().unwrap();
    let phone_dir = tempfile::tempdir().unwrap();
    let laptop = open_networked(laptop_dir.path(), "Laptop");
    let phone = open_networked(phone_dir.path(), "Phone");
    let (laptop_view, phone_view) = create_and_join(&laptop, &phone);

    // Both members are listed on both.
    let phone_info = wait_for(phone_view.views.library_info.updates.clone(), |info| {
        members(info) == ["Laptop", "Phone"]
    });
    assert_eq!(phone_info.library_name, "Music");
    let laptop_info = wait_for(laptop_view.views.library_info.updates.clone(), |info| {
        members(info) == ["Laptop", "Phone"]
    });
    assert_eq!(
        laptop_info.devices_message.as_deref(),
        Some("Phone joined the library")
    );
    assert_eq!(laptop_info.invitation_code, None);
    // Each shows the other as synced.
    for view in [&laptop_view, &phone_view] {
        wait_for(view.views.library_info.updates.clone(), |info| {
            info.devices
                .iter()
                .filter(|d| !d.this_device)
                .all(|device| {
                    matches!(device.sync.state, crate::SyncState::LastSynced(Some(_)))
                        && device.sync.reachability == crate::Reachability::Reachable
                })
        });
    }

    // An edit on the phone reaches the laptop without anyone asking.
    phone_view
        .commands
        .dispatch(crate::AppCommand::Tags(crate::TagCommand::CreateTag {
            name: "rock".to_owned(),
            with: None,
        }))
        .unwrap();
    wait_for(laptop_view.views.tags.updates.clone(), |tags| {
        tag_names(tags) == ["jazz", "rock"]
    });

    // Both know the library's discovery secret, drawn by the laptop.
    let catalog = |app: &crate::TapeApp| {
        let (_, TapeState::App(state)) = app.current_session_state() else {
            panic!("expected the app");
        };
        state.library.catalog.clone()
    };
    let secret = |app: &crate::TapeApp| {
        let catalog = catalog(app);
        app.inner
            .runtime
            .block_on(catalog.discovery_secret())
            .unwrap()
    };
    let drawn = secret(&laptop).expect("the creator draws a secret");
    assert_eq!(secret(&phone), Some(drawn));

    // Removing the phone preserves the creation credential.
    let phone_id = crate::tape::device_text(library_catalog(&phone).device_id());
    laptop_view
        .commands
        .dispatch(crate::AppCommand::Devices(
            crate::DeviceCommand::RemoveDevice {
                device_id: phone_id,
            },
        ))
        .unwrap();
    wait_for(laptop_view.views.library_info.updates.clone(), |info| {
        members(info) == ["Laptop"]
    });
    assert_eq!(secret(&laptop), Some(drawn));
}

/// The joined device stays in onboarding after its first sync, and its
/// library is not the active one, until the user is done with the screens:
/// then the library opens with the inviter's tracks.
#[test]
fn a_joined_library_opens_only_when_the_first_sync_is_done_and_onboarding_finished() {
    let laptop_dir = tempfile::tempdir().unwrap();
    let phone_dir = tempfile::tempdir().unwrap();
    let laptop = open_networked(laptop_dir.path(), "Laptop");
    let phone = open_networked(phone_dir.path(), "Phone");
    let laptop_view = app_with_library(&laptop);
    track_with_cover(&laptop);
    let (code, port) = invite(&laptop, &laptop_view);

    let phone_sessions = phone.watch_session();
    let onboarding = join_in_onboarding(&phone, &code, port, false);
    // The first sync is done, and the library waits for the screens.
    wait_for(onboarding.views.joining.updates.clone(), |joining| {
        *joining == crate::JoiningViewModel::Synced
    });
    assert_eq!(phone.mode(), TapeMode::Onboarding);
    let store = phone.device().store.clone();
    assert!(
        phone
            .inner
            .runtime
            .block_on(store.active_library())
            .unwrap()
            .is_none(),
        "the library must be inactive while the user is still onboarding"
    );

    onboarding
        .commands
        .dispatch(OnboardingCommand::Finish)
        .unwrap();
    wait_for(phone_sessions, |session| session.mode == TapeMode::App);
    assert!(
        phone
            .inner
            .runtime
            .block_on(store.active_library())
            .unwrap()
            .is_some()
    );
    let StateView::App(view) = phone.view_state() else {
        panic!("expected the opened library");
    };
    assert_eq!(view.views.catalog.view.listing().unwrap().total_count, 1);
    let tracks = phone
        .inner
        .runtime
        .block_on(library_catalog(&phone).tracks(tape_core::TrackQuery::new()))
        .unwrap();
    assert_eq!(tracks.len(), 1);
    // The search index, left out during the first sync, was built after it.
    let found = phone
        .inner
        .runtime
        .block_on(library_catalog(&phone).search("Track", 10))
        .unwrap();
    assert_eq!(
        found
            .iter()
            .filter(|hit| matches!(hit, tape_catalog::SearchResult::Track(_)))
            .count(),
        1
    );
}

/// The screens finished before the first sync is done (before joining,
/// here, as the mobile app does): the library opens once the sync is.
#[test]
fn finishing_before_the_first_sync_is_done_opens_the_library_when_it_is() {
    let laptop_dir = tempfile::tempdir().unwrap();
    let phone_dir = tempfile::tempdir().unwrap();
    let laptop = open_networked(laptop_dir.path(), "Laptop");
    let phone = open_networked(phone_dir.path(), "Phone");
    let laptop_view = app_with_library(&laptop);
    track_with_cover(&laptop);
    let _phone_view = invite_and_join(&laptop, &laptop_view, &phone);
    let tracks = phone
        .inner
        .runtime
        .block_on(library_catalog(&phone).tracks(tape_core::TrackQuery::new()))
        .unwrap();
    assert_eq!(tracks.len(), 1);
}

#[test]
fn shutting_down_during_onboarding_stops_the_join() {
    let laptop_dir = tempfile::tempdir().unwrap();
    let phone_dir = tempfile::tempdir().unwrap();
    let laptop = open_networked(laptop_dir.path(), "Laptop");
    let phone = open_networked(phone_dir.path(), "Phone");
    let laptop_view = app_with_library(&laptop);
    let (code, port) = invite(&laptop, &laptop_view);
    let onboarding = join_in_onboarding(&phone, &code, port, false);

    phone.shutdown();
    onboarding
        .commands
        .dispatch(OnboardingCommand::Finish)
        .unwrap();
    let opening = phone.inner.runtime.block_on(async {
        let mut joining = onboarding.views.joining.updates;
        tokio::time::timeout(
            Duration::from_millis(500),
            joining.wait_for(|joining| *joining == crate::JoiningViewModel::Opening),
        )
        .await
        .is_ok_and(|result| result.is_ok())
    });
    assert!(!opening);
    assert_eq!(phone.mode(), TapeMode::Onboarding);
    assert!(
        phone
            .inner
            .runtime
            .block_on(phone.device().store.active_library())
            .unwrap()
            .is_none()
    );
}

/// A removed device paired again comes back under a new device id, with
/// the same key: it replaces the copy it kept, and edits flow again both
/// ways (ADR 0001, RemoveDevice).
#[test]
fn a_removed_device_paired_again_syncs_under_a_new_device_id() {
    let laptop_dir = tempfile::tempdir().unwrap();
    let phone_dir = tempfile::tempdir().unwrap();
    let laptop = open_networked(laptop_dir.path(), "Laptop");
    let phone = open_networked(phone_dir.path(), "Phone");
    let (laptop_view, phone_view) = create_and_join(&laptop, &phone);
    wait_for(laptop_view.views.library_info.updates.clone(), |info| {
        members(info) == ["Laptop", "Phone"]
    });
    let old_id = library_catalog(&phone).device_id();

    // Removed, the phone writes something nobody will accept.
    laptop_view
        .commands
        .dispatch(crate::AppCommand::Devices(
            crate::DeviceCommand::RemoveDevice {
                device_id: crate::tape::device_text(old_id),
            },
        ))
        .unwrap();
    wait_for(laptop_view.views.library_info.updates.clone(), |info| {
        members(info) == ["Laptop"]
    });
    phone_view
        .commands
        .dispatch(crate::AppCommand::Tags(crate::TagCommand::CreateTag {
            name: "refused".to_owned(),
            with: None,
        }))
        .unwrap();
    wait_for(phone_view.views.tags.updates.clone(), |tags| {
        tag_names(tags) == ["jazz", "refused"]
    });
    drop(phone_view);

    // Paired again, from the onboarding screen.
    phone.enter_onboarding(phone.device());
    let phone_view = invite_and_join(&laptop, &laptop_view, &phone);
    wait_for(laptop_view.views.library_info.updates.clone(), |info| {
        members(info) == ["Laptop", "Phone"]
    });
    let new_id = library_catalog(&phone).device_id();
    assert_ne!(new_id, old_id);
    // Its copy was replaced by the members' library.
    wait_for(phone_view.views.tags.updates.clone(), |tags| {
        tag_names(tags) == ["jazz"]
    });
    let laptop_members = laptop
        .inner
        .runtime
        .block_on(library_catalog(&laptop).devices())
        .unwrap();
    assert!(laptop_members.iter().any(|device| device.id == new_id));
    assert!(laptop_members.iter().all(|device| device.id != old_id));
    // One record of the library on the phone, in a folder of its own; the
    // previous copy is gone.
    let records = phone
        .inner
        .runtime
        .block_on(phone.device().store.libraries())
        .unwrap();
    assert_eq!(records.len(), 1);
    let old_folder = phone
        .device()
        .store
        .library_db_path(&records[0].library_id, old_id)
        .unwrap();
    assert!(!old_folder.parent().unwrap().exists());

    // Edits flow both ways again.
    phone_view
        .commands
        .dispatch(crate::AppCommand::Tags(crate::TagCommand::CreateTag {
            name: "back".to_owned(),
            with: None,
        }))
        .unwrap();
    wait_for(laptop_view.views.tags.updates.clone(), |tags| {
        tag_names(tags) == ["back", "jazz"]
    });
    laptop_view
        .commands
        .dispatch(crate::AppCommand::Tags(crate::TagCommand::CreateTag {
            name: "rock".to_owned(),
            with: None,
        }))
        .unwrap();
    wait_for(phone_view.views.tags.updates.clone(), |tags| {
        tag_names(tags) == ["back", "jazz", "rock"]
    });
}

/// Both devices restart on new ports, so neither address they remember
/// works any more (as after moving to another network): discovery finds
/// them again, and edits flow as before.
#[test]
fn offline_member_after_removal_finds_members_again_on_new_ports() {
    let laptop_dir = tempfile::tempdir().unwrap();
    let phone_dir = tempfile::tempdir().unwrap();
    // A private mDNS port on loopback, away from the real network.
    let discovery = tape_network::discovery::DiscoveryConfig::Mdns {
        port: 30_000 + (std::process::id() % 10_000) as u16,
        loopback: true,
    };
    let open = |dir: &Path, name: &str| open_networked_with(dir, name, Some(discovery.clone()));

    let laptop = open(laptop_dir.path(), "Laptop");
    let phone = open(phone_dir.path(), "Phone");
    let (laptop_view, phone_view) = create_and_join(&laptop, &phone);
    wait_for(laptop_view.views.library_info.updates.clone(), |info| {
        members(info) == ["Laptop", "Phone"]
    });
    let port = |app: &TapeApp| {
        app.device()
            .network
            .as_ref()
            .unwrap()
            .lan
            .local_addr()
            .port()
    };
    let old_ports = (port(&laptop), port(&phone));
    drop(phone_view);
    drop(phone);
    // The phone misses a removal, which used to rotate the secret.
    let library = open_library(&laptop);
    laptop.inner.runtime.block_on(async {
        let catalog = &library.catalog;
        let before = catalog.discovery_secret().await.unwrap();
        let removed = tape_core::ops::DeviceId(0xdead);
        catalog
            .add_device(
                removed,
                tape_network::identity::Identity::generate().unwrap().key(),
                "Old device",
            )
            .await
            .unwrap();
        catalog.remove_device(removed).await.unwrap();
        assert_eq!(catalog.discovery_secret().await.unwrap(), before);
    });
    drop(library);
    drop(laptop_view);
    drop(laptop);

    let laptop = open(laptop_dir.path(), "Laptop");
    let phone = open(phone_dir.path(), "Phone");
    // Every remembered address is stale: neither can reach the other
    // without discovery.
    assert_ne!(port(&laptop), old_ports.0);
    assert_ne!(port(&phone), old_ports.1);
    let laptop_view = app_view(&laptop);
    let phone_view = app_view(&phone);

    phone_view
        .commands
        .dispatch(crate::AppCommand::Tags(crate::TagCommand::CreateTag {
            name: "rock".to_owned(),
            with: None,
        }))
        .unwrap();
    wait_for(laptop_view.views.tags.updates.clone(), |tags| {
        tag_names(tags) == ["jazz", "rock"]
    });
    // The laptop now knows the phone at its new port.
    let phone_peer = phone.device().identity.peer_id();
    let known = tape_network::lan::Peers::addresses(
        &*laptop.device().network.as_ref().unwrap().peers,
        &phone_peer,
    );
    assert_eq!(
        known.first().map(|address| address.port()),
        Some(port(&phone))
    );
}

#[test]
fn a_member_that_missed_an_addition_syncs_without_the_inviter() {
    let laptop_dir = tempfile::tempdir().unwrap();
    let phone_dir = tempfile::tempdir().unwrap();
    let tablet_dir = tempfile::tempdir().unwrap();
    let discovery = tape_network::discovery::DiscoveryConfig::Mdns {
        port: 40_000 + (std::process::id() % 10_000) as u16,
        loopback: true,
    };
    let open = |dir: &Path, name: &str| open_networked_with(dir, name, Some(discovery.clone()));
    let laptop = open(laptop_dir.path(), "Laptop");
    let phone = open(phone_dir.path(), "Phone");
    let (laptop_view, phone_view) = create_and_join(&laptop, &phone);
    drop(laptop_view);
    drop(laptop);
    let tablet = open(tablet_dir.path(), "Tablet");
    let tablet_view = invite_and_join(&phone, &phone_view, &tablet);
    wait_for(tablet_view.views.library_info.updates.clone(), |info| {
        members(info) == ["Laptop", "Phone", "Tablet"]
    });
    drop(phone_view);
    drop(phone);
    let laptop = open(laptop_dir.path(), "Laptop");
    let laptop_view = app_view(&laptop);
    tablet_view
        .commands
        .dispatch(crate::AppCommand::Tags(crate::TagCommand::CreateTag {
            name: "without inviter".into(),
            with: None,
        }))
        .unwrap();
    wait_for(laptop_view.views.tags.updates.clone(), |tags| {
        tag_names(tags) == ["jazz", "without inviter"]
    });
    wait_for(laptop_view.views.library_info.updates.clone(), |info| {
        members(info) == ["Laptop", "Phone", "Tablet"]
    });
}

#[test]
fn independently_paired_devices_find_each_other_without_knowing_eithers_key() {
    let a_dir = tempfile::tempdir().unwrap();
    let b_dir = tempfile::tempdir().unwrap();
    let c_dir = tempfile::tempdir().unwrap();
    let d_dir = tempfile::tempdir().unwrap();
    // Pair through two isolated copies of the original library.
    let a = open_networked(a_dir.path(), "A");
    let b = open_networked(b_dir.path(), "B");
    let (a_view, b_view) = create_and_join(&a, &b);
    drop(b_view);
    drop(b);
    let c = open_networked(c_dir.path(), "C");
    let c_view = invite_and_join(&a, &a_view, &c);
    wait_for(c_view.views.library_info.updates.clone(), |info| {
        members(info) == ["A", "B", "C"]
    });
    wait_for(c_view.views.tags.updates.clone(), |tags| {
        tag_names(tags) == ["jazz"]
    });
    drop((a_view, c_view));
    drop(a);
    drop(c);
    let b = open_networked(b_dir.path(), "B");
    let b_view = app_view(&b);
    let d = open_networked(d_dir.path(), "D");
    let d_view = invite_and_join(&b, &b_view, &d);
    wait_for(d_view.views.library_info.updates.clone(), |info| {
        members(info) == ["A", "B", "D"]
    });
    wait_for(d_view.views.tags.updates.clone(), |tags| {
        tag_names(tags) == ["jazz"]
    });
    drop((b_view, d_view));
    drop(b);
    drop(d);
    // Neither inviter is online. C and D share only the credential.
    let discovery = tape_network::discovery::DiscoveryConfig::Mdns {
        port: 50_000 + (std::process::id() % 10_000) as u16,
        loopback: true,
    };
    let c = open_networked_with(c_dir.path(), "C", Some(discovery.clone()));
    let d = open_networked_with(d_dir.path(), "D", Some(discovery));
    let c_view = app_view(&c);
    let d_view = app_view(&d);
    c_view
        .commands
        .dispatch(crate::AppCommand::Tags(crate::TagCommand::CreateTag {
            name: "found".into(),
            with: None,
        }))
        .unwrap();
    wait_for(d_view.views.tags.updates.clone(), |tags| {
        tag_names(tags) == ["found", "jazz"]
    });
    for view in [&c_view, &d_view] {
        wait_for(view.views.library_info.updates.clone(), |info| {
            members(info) == ["A", "B", "C", "D"]
        });
    }
}

/// The laptop imported two tracks; the phone joins, sees them, cannot play
/// them, downloads the library, and then has the very same files.
#[test]
fn a_joined_device_downloads_the_library_on_demand() {
    let laptop_dir = tempfile::tempdir().unwrap();
    let album = music(laptop_dir.path(), SIMPLE);
    let phone_dir = tempfile::tempdir().unwrap();
    let laptop = open_networked(laptop_dir.path(), "Laptop");
    let phone = open_networked(phone_dir.path(), "Phone");
    let (laptop_view, phone_view) = create_and_join(&laptop, &phone);

    import(&laptop_view, &album, |import| import.imported == 2);
    // The phone learns of them at the next sync, without their files.
    phone_view
        .commands
        .dispatch(crate::AppCommand::Catalog(
            crate::CatalogCommand::RefreshLibrary,
        ))
        .unwrap();
    let catalog = |app: &TapeApp| {
        let (_, crate::tape::TapeState::App(state)) = app.current_session_state() else {
            panic!("expected the app");
        };
        state.library.catalog.clone()
    };
    let phone_catalog = catalog(&phone);
    let tracks = || {
        phone
            .inner
            .runtime
            .block_on(phone_catalog.tracks(tape_core::TrackQuery::new()))
            .unwrap()
    };
    let started = std::time::Instant::now();
    while tracks().len() < 2 {
        assert!(started.elapsed() < Duration::from_secs(40), "no sync");
        std::thread::sleep(Duration::from_millis(100));
    }
    let source = library_tracks(&phone);
    let playable = |track: &tape_catalog::Track| {
        phone
            .inner
            .runtime
            .block_on(source.item(track_id(&track.id)))
    };
    assert!(tracks().iter().all(|track| playable(track).is_none()));

    phone_view
        .commands
        .dispatch(crate::AppCommand::Files(crate::FileCommand::Download(
            crate::DownloadScope::Library,
        )))
        .unwrap();
    let downloads = wait_for(phone_view.views.downloads.updates.clone(), |downloads| {
        downloads.done > 0 && downloads.remaining == 0
    });
    assert!(downloads.failures.is_empty(), "{:?}", downloads.failures);

    // Every track plays from a file identical to the laptop's.
    for track in tracks() {
        let Some(item) = playable(&track) else {
            panic!("{} was not downloaded", track.title);
        };
        let bytes = std::fs::read(&item.path).unwrap();
        assert_eq!(
            tape_core::ops::BlobId(*blake3::hash(&bytes).as_bytes()),
            track.blob_id
        );
    }

    // Asking again finds nothing to do.
    phone_view
        .commands
        .dispatch(crate::AppCommand::Files(crate::FileCommand::Download(
            crate::DownloadScope::Library,
        )))
        .unwrap();
    wait_for(phone_view.views.downloads.updates.clone(), |downloads| {
        downloads.message.as_deref() == Some("Nothing to download")
    });

    // A downloaded file deleted behind the app's back is shown missing,
    // and asking for the library again does not download it: the user is
    // told, nothing is done by itself.
    let lost = tracks().remove(0);
    let path = playable(&lost).unwrap().path;
    std::fs::remove_file(&path).unwrap();
    phone_view
        .commands
        .dispatch(crate::AppCommand::Files(crate::FileCommand::Download(
            crate::DownloadScope::Library,
        )))
        .unwrap();
    wait_for(phone_view.views.catalog.updates.clone(), |catalog| {
        track_rows(catalog)
            .iter()
            .find(|shown| shown.id == lost.id)
            .is_some_and(|shown| matches!(shown.file, crate::FileStatus::Missing))
    });
    assert_eq!(
        phone_view
            .views
            .downloads
            .updates
            .borrow()
            .message
            .as_deref(),
        Some("Nothing to download")
    );
    std::thread::sleep(Duration::from_millis(500));
    assert!(!path.exists());
    assert!(playable(&lost).is_none());

    // Asked for alone, its file is downloaded again.
    phone_view
        .commands
        .dispatch(crate::AppCommand::Files(crate::FileCommand::Download(
            crate::DownloadScope::Track(lost.id.clone()),
        )))
        .unwrap();
    until_synced("the lost file back", || playable(&lost).is_some());
    until_reported("the track here again", &phone_view, |rows| {
        rows.iter()
            .any(|row| row.id == lost.id && matches!(row.file, crate::FileStatus::Local(_)))
    });
}

// Joining a library fetches its covers (ADR 0005, section 1).

/// A file with real content in the app's folders, with its storage row;
/// its blob.
/// A PNG of `width` by `height` pixels.
fn png(width: u32, height: u32) -> Vec<u8> {
    let mut bytes = std::io::Cursor::new(Vec::new());
    image::DynamicImage::new_rgb8(width, height)
        .write_to(&mut bytes, image::ImageFormat::Png)
        .unwrap();
    bytes.into_inner()
}

fn real_file(app: &TapeApp, bytes: &[u8], cover: bool) -> tape_core::ops::BlobId {
    let blob = tape_core::ops::BlobId(*blake3::hash(bytes).as_bytes());
    let paths = app.inner.services.library_storage.as_ref();
    let path = if cover {
        paths.artwork_original_path(&blob, None)
    } else {
        paths.audio_path(&blob, None)
    };
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(&path, bytes).unwrap();
    let row = tape_storage::StoredFile {
        blob,
        path,
        status: present(),
        size: bytes.len() as u64,
        image: cover
            .then(|| crate::store::library::image_size(bytes))
            .flatten(),
    };
    app.inner
        .runtime
        .block_on(app.device().store.files.record(&[row]))
        .unwrap();
    blob
}

/// A track and its cover, both files here. Returns their blobs.
fn track_with_cover(app: &TapeApp) -> (tape_core::ops::BlobId, tape_core::ops::BlobId) {
    let song: Vec<u8> = (0..3000u32).map(|i| (i * 7) as u8).collect();
    let picture: Vec<u8> = (0..2000u32).map(|i| (i * 13) as u8).collect();
    let audio = real_file(app, &song, false);
    let cover = real_file(app, &picture, true);
    let track = tape_core::ops::NewTrack {
        blob: audio,
        size: song.len() as u64,
        cover: Some(tape_core::ops::Cover {
            blob: cover,
            size: picture.len() as u64,
        }),
        ..plain_track(0)
    };
    let library = open_library(app);
    app.inner
        .runtime
        .block_on(library.catalog.register_tracks(vec![track]))
        .unwrap();
    (audio, cover)
}

fn file_row(app: &TapeApp, blob: tape_core::ops::BlobId) -> Option<tape_storage::StoredFile> {
    app.inner
        .runtime
        .block_on(app.device().store.files.get(blob))
        .unwrap()
}

fn has_file(app: &TapeApp, blob: tape_core::ops::BlobId) -> bool {
    file_row(app, blob).is_some_and(|file| file.status == present())
}

/// A local change: the phone syncs at once, instead of at its next round.
fn sync_now(view: &AppCommandView, tag: &str) {
    view.commands
        .dispatch(crate::AppCommand::Tags(crate::TagCommand::CreateTag {
            name: tag.to_owned(),
            with: None,
        }))
        .unwrap();
}

/// Sets the track's cover on `app`, as an edit.
fn set_cover(app: &TapeApp, cover: tape_core::ops::BlobId, size: u64) {
    let track = app
        .inner
        .runtime
        .block_on(library_catalog(app).tracks(tape_core::TrackQuery::new()))
        .unwrap()
        .remove(0);
    let result = app
        .inner
        .runtime
        .block_on(app.edit_tracks(vec![crate::TrackEdit {
            track: track.id.clone(),
            field: crate::TrackField::Cover,
            before: track.field(crate::TrackField::Cover),
            after: crate::TrackValue::Cover(Some(tape_core::ops::Cover { blob: cover, size })),
        }]))
        .unwrap();
    assert_eq!(result.written, 1);
}

/// The files the device's downloads did, and their generation (which any
/// file begun, ended or failed changes).
fn downloaded(app: &TapeApp) -> (usize, u64) {
    let state = app.device().network.as_ref().unwrap().downloads.state();
    let state = state.borrow();
    (state.done, state.generation)
}

/// The laptop has a track and its cover; the phone joins and, without any
/// command, gets the cover and not the audio. A cover it lost is asked for
/// again at a later round; the audio never is.
#[test]
fn joining_a_library_downloads_its_covers_and_nothing_else() {
    let laptop_dir = tempfile::tempdir().unwrap();
    let phone_dir = tempfile::tempdir().unwrap();
    let laptop = open_networked(laptop_dir.path(), "Laptop");
    let phone = open_networked(phone_dir.path(), "Phone");
    let laptop_view = app_with_library(&laptop);
    let (audio, cover) = track_with_cover(&laptop);
    let phone_view = invite_and_join(&laptop, &laptop_view, &phone);

    until_synced("the cover on the phone", || {
        file_row(&phone, cover).is_some_and(|file| file.status == tape_storage::Status::Present)
    });
    let file = file_row(&phone, cover).unwrap();
    assert_eq!(
        std::fs::read(&file.path).unwrap(),
        std::fs::read(file_row(&laptop, cover).unwrap().path).unwrap()
    );
    // The views show the track.
    until_reported("the track on the phone", &phone_view, |rows| {
        rows.len() == 1 && matches!(rows[0].file, crate::FileStatus::Remote)
    });
    std::thread::sleep(Duration::from_millis(500));
    assert!(file_row(&phone, audio).is_none(), "the audio came too");
    // Covers download silently: no download indicator or audio count, while generation bumps.
    let (done, first_generation) = downloaded(&phone);
    assert_eq!(done, 0);
    assert!(first_generation > 0);
    assert!(!phone_view.views.downloads.updates.borrow().active);
    // The laptop has every cover: nothing was requested there.
    assert_eq!(downloaded(&laptop), (0, 0));

    // A later round, with the cover gone, asks for it again, and only it.
    std::fs::remove_file(&file.path).unwrap();
    phone
        .inner
        .runtime
        .block_on(phone.device().store.files.remove(cover))
        .unwrap();
    sync_now(&phone_view, "blues");
    until_synced("the cover back on the phone", || has_file(&phone, cover));
    std::thread::sleep(Duration::from_millis(500));
    assert!(file_row(&phone, audio).is_none(), "the audio came too");
    // Still silent: no audio count, while generation advances again.
    let (done, second_generation) = downloaded(&phone);
    assert_eq!(done, 0);
    assert!(second_generation > first_generation);
    assert!(!phone_view.views.downloads.updates.borrow().active);

    // An actual lost file is restored even when its storage row remains.
    let file = file_row(&phone, cover).unwrap();
    std::fs::remove_file(&file.path).unwrap();
    phone
        .inner
        .runtime
        .block_on(phone.device().store.files.locate(cover))
        .unwrap();
    assert_eq!(
        file_row(&phone, cover).unwrap().status,
        tape_storage::Status::Missing
    );
    sync_now(&phone_view, "restore-artwork");
    until_synced("the missing cover restored", || has_file(&phone, cover));
    assert!(file_row(&phone, audio).is_none(), "the audio came too");
}

/// A cover the phone knows of but lacks when it starts (its app stopped
/// before the download, or the edit arrived while it was off) comes at its
/// first sync, with no new operation to tell it.
#[test]
fn a_missing_cover_is_fetched_at_the_first_sync_after_a_restart() {
    let laptop_dir = tempfile::tempdir().unwrap();
    let phone_dir = tempfile::tempdir().unwrap();
    let laptop = open_networked(laptop_dir.path(), "Laptop");
    let phone = open_networked(phone_dir.path(), "Phone");
    let laptop_view = app_with_library(&laptop);
    let (_, cover) = track_with_cover(&laptop);
    let phone_view = invite_and_join(&laptop, &laptop_view, &phone);
    until_synced("the cover on the phone", || has_file(&phone, cover));

    let path = file_row(&phone, cover).unwrap().path;
    phone
        .inner
        .runtime
        .block_on(phone.device().store.files.remove(cover))
        .unwrap();
    std::fs::remove_file(path).unwrap();
    phone.shutdown();
    drop(phone_view);
    drop(phone);

    let phone = open_networked(phone_dir.path(), "Phone");
    assert_eq!(phone.mode(), TapeMode::App);
    until_synced("the cover back on the phone", || has_file(&phone, cover));
}

/// The phone learns of a new cover while the only device with the image
/// cannot give it: the transfer fails, silently. Once the image is there,
/// the next sync gets it, and the album and the player show it.
#[test]
fn a_cover_that_failed_to_download_comes_at_a_later_sync_and_is_shown() {
    let laptop_dir = tempfile::tempdir().unwrap();
    let phone_dir = tempfile::tempdir().unwrap();
    let laptop = open_networked(laptop_dir.path(), "Laptop");
    let phone = open_networked(phone_dir.path(), "Phone");
    let laptop_view = app_with_library(&laptop);
    let (audio, old_cover) = track_with_cover(&laptop);
    let phone_view = invite_and_join(&laptop, &laptop_view, &phone);
    until_synced("the first cover", || has_file(&phone, old_cover));

    // The cover is set before its image is on the laptop.
    let picture = png(40, 30);
    let new_cover = tape_core::ops::BlobId(*blake3::hash(&picture).as_bytes());
    set_cover(&laptop, new_cover, picture.len() as u64);
    let phone_catalog = library_catalog(&phone);
    until_synced("the edit on the phone", || {
        phone
            .inner
            .runtime
            .block_on(phone_catalog.tracks(tape_core::TrackQuery::new()))
            .unwrap()[0]
            .cover_art
            == Some(new_cover)
    });
    // The phone asks for it in vain.
    std::thread::sleep(Duration::from_millis(1000));
    assert!(
        (phone.device().network.as_ref().unwrap().downloads.state())
            .borrow()
            .is_idle()
    );
    assert!(file_row(&phone, new_cover).is_none());
    // Not shown as a failure: the app asked, not the user.
    assert!(
        (phone.device().network.as_ref().unwrap().downloads.state())
            .borrow()
            .failures
            .is_empty()
    );

    // The image arrives on the laptop; the phone's next sync gets it.
    assert_eq!(real_file(&laptop, &picture, true), new_cover);
    sync_now(&phone_view, "later");
    until_synced("the cover on the phone", || has_file(&phone, new_cover));
    assert!(file_row(&phone, audio).is_none(), "the audio came too");
    // The track's row shows it (a thumbnail of it, or the original), with
    // no refresh asked.
    let paths = phone.inner.services.library_storage.clone();
    let mut shown: Vec<_> = (paths.artwork_thumbnail_specs().into_iter())
        .map(|spec| paths.artwork_thumbnail_path(&new_cover, spec))
        .collect();
    shown.push(file_row(&phone, new_cover).unwrap().path);
    let is_shown = || {
        let rows = rows(&phone_view);
        rows.len() == 1
            && (rows[0].artwork.as_ref())
                .and_then(|artwork| artwork.path(64))
                .is_some_and(|path| shown.iter().any(|shown| shown == path))
    };
    until_synced("the new cover shown", is_shown);
}

/// ADR 0006, section 5: an unchanged file imported before is not read
/// again; a changed one is.
#[test]
fn importing_again_reads_only_the_files_that_changed() {
    let dir = tempfile::tempdir().unwrap();
    let album = music(dir.path(), ALBUM);
    let importer = Arc::new(TestImporter::default());
    let app = open_with_importer(&dir.path().join("app"), Arc::clone(&importer));
    let view = app_with_library(&app);
    let prepared = || importer.prepared.load(std::sync::atomic::Ordering::Relaxed);

    import(&view, &album, |import| import.imported == 4);
    assert_eq!(prepared(), 4);

    let again = import(&view, &album, |import| import.already_there == 4);
    assert_eq!((again.imported, again.done), (0, 4));
    assert_eq!(prepared(), 4, "unchanged files were read again");

    // A file touched (its tags edited, say): read again, the same track.
    let touched = std::fs::File::options()
        .write(true)
        .open(album.join("sine.wav"))
        .unwrap();
    touched
        .set_modified(std::time::SystemTime::now() + Duration::from_secs(60))
        .unwrap();
    let third = import(&view, &album, |import| {
        import.already_there == 4 && prepared() == 5
    });
    assert_eq!(third.imported, 0);
}

/// ADR 0006, section 4: a file whose track the library has, but which is
/// not here (missing), is put back by importing it again.
#[test]
fn importing_again_puts_a_missing_file_back() {
    let dir = tempfile::tempdir().unwrap();
    let music = music(dir.path(), SIMPLE);
    let app = open_with_storage(&dir.path().join("app"));
    let view = app_with_library(&app);
    import(&view, &music, |import| import.imported == 2);
    view.commands
        .dispatch(crate::AppCommand::Catalog(
            crate::CatalogCommand::RefreshLibrary,
        ))
        .unwrap();
    let catalog = wait_for(view.views.catalog.updates.clone(), |catalog| {
        track_rows(catalog).len() == 2
    });
    let row = track_rows(&catalog).remove(0);
    let crate::FileStatus::Local(path) = row.file.clone() else {
        panic!("an imported track is local: {:?}", row.file);
    };
    std::fs::remove_file(&path).unwrap();
    view.commands
        .dispatch(crate::AppCommand::Catalog(
            crate::CatalogCommand::RefreshLibrary,
        ))
        .unwrap();
    wait_for(view.views.catalog.updates.clone(), |catalog| {
        track_rows(catalog)
            .iter()
            .any(|shown| shown.id == row.id && shown.file == crate::FileStatus::Missing)
    });

    let again = import(&view, &music, |import| import.already_there == 2);
    assert_eq!(again.imported, 0);
    view.commands
        .dispatch(crate::AppCommand::Catalog(
            crate::CatalogCommand::RefreshLibrary,
        ))
        .unwrap();
    wait_for(view.views.catalog.updates.clone(), |catalog| {
        track_rows(catalog)
            .iter()
            .any(|shown| shown.id == row.id && matches!(shown.file, crate::FileStatus::Local(_)))
    });
    assert!(path.exists());
}

/// Files that are not audio, whatever their name, are reported, and the
/// others imported.
#[test]
fn files_that_cannot_be_imported_are_reported() {
    let dir = tempfile::tempdir().unwrap();
    let music = music(dir.path(), SIMPLE);
    std::fs::write(music.join("fake.mp3"), b"not audio").unwrap();
    let app = open_with_storage(&dir.path().join("app"));
    let view = app_with_library(&app);

    let done = import(&view, &music, |import| import.done == 3);

    assert_eq!((done.imported, done.unsupported, done.failed), (2, 1, 0));
    assert_eq!(done.problems.len(), 1);
    assert!(done.problems[0].0.ends_with("fake.mp3"));
    // Nothing left behind in the scratch folder.
    let scratch = dir.path().join("app/files/import");
    assert_eq!(std::fs::read_dir(scratch).unwrap().count(), 0);
}

/// ADR 0006, section 2: a device without an importer (mobile) cannot
/// import, and says so.
#[test]
fn a_device_without_an_importer_cannot_import() {
    let dir = tempfile::tempdir().unwrap();
    let music = music(dir.path(), SIMPLE);
    let app = open_app(
        TapeAppConfig::new("test-device", dir.path().join("app/tape.db")),
        storage_services(&dir.path().join("app"), None),
    );
    let view = app_with_library(&app);
    assert!(!view.views.status.updates.borrow().can_import);

    view.commands
        .dispatch(crate::AppCommand::Imports(
            crate::ImportCommand::ImportPaths(vec![music]),
        ))
        .unwrap();

    let status = wait_for(view.views.status.updates.clone(), |status| {
        status.last_error.is_some()
    });
    assert!(
        status
            .last_error
            .as_ref()
            .unwrap()
            .to_string()
            .contains("not available on this device")
    );
}

/// Astra's review of ADR 0006: files left being written by a run that
/// stopped are settled at the next start even with the network off (no
/// download service does it then): a whole file is kept, the others
/// forgotten. Otherwise an import would take their rows for running
/// downloads and drop its copies.
#[test]
fn files_left_being_written_are_settled_at_start_without_network() {
    let dir = tempfile::tempdir().unwrap();
    let music = music(dir.path(), SIMPLE);
    let app_dir = dir.path().join("app");
    let app = open_with_storage(&app_dir);
    let view = app_with_library(&app);
    import(&view, &music, |import| import.imported == 2);
    drop(view);
    drop(app);

    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    let files = runtime
        .block_on(tape_storage::Storage::open(
            &app_dir.join("tape.db"),
            &app_dir.join("files"),
        ))
        .unwrap();
    let present = runtime
        .block_on(files.with_status(tape_storage::Status::Present))
        .unwrap();
    // One whole file left "downloading", one cut short, one never written.
    let whole = present[0].clone();
    let corrupt = present[1].clone();
    std::fs::write(&corrupt.path, b"cut short").unwrap();
    let ghost = tape_storage::StoredFile {
        blob: tape_core::ops::BlobId([7; 32]),
        path: app_dir.join("files/audio/ghost.flac"),
        status: tape_storage::Status::Downloading,
        size: 10,
        image: None,
    };
    runtime.block_on(async {
        for file in [&whole, &corrupt] {
            files
                .set_status(file.blob, tape_storage::Status::Downloading)
                .await
                .unwrap();
        }
        assert!(
            files
                .claim_many(std::slice::from_ref(&ghost))
                .await
                .unwrap()[0]
        );
    });

    let _reopened = open_with_storage(&app_dir);

    runtime.block_on(async {
        assert_eq!(files.get(whole.blob).await.unwrap(), Some(whole.clone()));
        assert_eq!(files.get(corrupt.blob).await.unwrap(), None);
        assert!(!corrupt.path.exists(), "the file cut short was kept");
        assert_eq!(files.get(ghost.blob).await.unwrap(), None);
    });
}

// Playing, against the simulated player (ADR 0007).

/// Makes simulated players and keeps their handles, in the order made.
#[derive(Default)]
struct SimPlayers {
    handles: std::sync::Mutex<Vec<tape_player::SimHandle>>,
}

impl crate::PlayerFactory for SimPlayers {
    fn create(&self) -> Result<tape_player::NewPlayer, String> {
        let (events, receiver) = tokio::sync::mpsc::unbounded_channel();
        let (player, handle) = tape_player::SimPlayer::new(events);
        self.handles.lock().unwrap().push(handle);
        Ok((Box::new(player), receiver))
    }
}

impl SimPlayers {
    fn made(&self) -> usize {
        self.handles.lock().unwrap().len()
    }

    fn handle(&self, index: usize) -> tape_player::SimHandle {
        self.handles.lock().unwrap()[index].clone()
    }
}

/// Waits (a few seconds at most) for `condition`.
fn until(what: &str, mut condition: impl FnMut() -> bool) {
    let started = std::time::Instant::now();
    while !condition() {
        assert!(
            started.elapsed() < Duration::from_secs(10),
            "timed out waiting for {what}"
        );
        std::thread::sleep(Duration::from_millis(10));
    }
}

/// An app with the library of the three files, played by simulated players.
fn app_with_players(dir: &Path) -> (TapeApp, AppCommandView, Arc<SimPlayers>) {
    let players = Arc::new(SimPlayers::default());
    let (app, view) = app_with_player_factory(dir, players.clone());
    (app, view, players)
}

fn app_with_player_factory(
    dir: &Path,
    player: Arc<dyn crate::PlayerFactory>,
) -> (TapeApp, AppCommandView) {
    let app = open_app(
        TapeAppConfig::new("test-device", dir.join("tape.db")),
        TapeAppServices {
            player,
            ..storage_services(dir, Some(Arc::default()))
        },
    );
    let view = app_with_library(&app);
    let music = music(dir, &["sine.flac", "sine.mp3", "sine.wav"]);
    import(&view, &music, |import| import.imported == 3);
    view.commands
        .dispatch(crate::AppCommand::Catalog(
            crate::CatalogCommand::RefreshLibrary,
        ))
        .unwrap();
    wait_for(view.views.catalog.updates.clone(), |catalog| {
        track_rows(catalog).len() == 3
    });
    (app, view)
}

fn rows(view: &AppCommandView) -> Vec<crate::TrackRowViewModel> {
    track_rows(&view.views.catalog.updates.borrow())
}

fn catalog_version(view: &AppCommandView) -> crate::CatalogVersion {
    view.views.catalog.updates.borrow().version()
}

fn tracklist_version(view: &AppCommandView) -> crate::TracklistVersion {
    view.views.tracklist.updates.borrow().version
}

fn player_version(view: &AppCommandView) -> crate::PlayerVersion {
    view.views
        .player
        .updates
        .borrow()
        .as_ref()
        .expect("player view should be loaded")
        .version
}

fn play(view: &AppCommandView, row: &crate::TrackRowViewModel) {
    view.commands
        .dispatch(crate::AppCommand::Playback(crate::PlaybackCommand::Play {
            version: catalog_version(view),
            order: crate::Order::StartingAt(row.id.clone()),
        }))
        .unwrap();
}

/// Makes its players only once the test lets it: a play command waits for
/// the player it needs.
struct GatedPlayers {
    players: SimPlayers,
    gate: std::sync::Mutex<std::sync::mpsc::Receiver<()>>,
}

impl crate::PlayerFactory for GatedPlayers {
    fn create(&self) -> Result<tape_player::NewPlayer, String> {
        let _ = self.gate.lock().unwrap().recv();
        self.players.create()
    }
}

#[test]
fn commands_of_one_owner_run_in_the_order_they_were_dispatched() {
    let dir = tempfile::tempdir().unwrap();
    let (_app, view, players) = app_with_players(dir.path());
    let all = rows(&view);
    let op = |row: &crate::TrackRowViewModel| tape_core::ops::TrackId::try_from(&row.id).unwrap();

    // Skip is a no-op unless the play before it has run first.
    play(&view, &all[0]);
    dispatch(
        &view,
        crate::AppCommand::Playback(crate::PlaybackCommand::Skip),
    );
    until("the second track", || {
        players.made() == 1 && players.handle(0).current() == Some(op(&all[1]))
    });
}

#[test]
fn the_tracks_of_a_duel_play_side_by_side_and_keep_their_place() {
    let dir = tempfile::tempdir().unwrap();
    let (_app, view, players) = app_with_players(dir.path());
    let op = |id: &tape_core::TrackId| tape_core::ops::TrackId::try_from(id).unwrap();
    let catalog = |command| dispatch(&view, crate::AppCommand::Catalog(command));
    play(&view, &rows(&view)[0]);
    until("the main player", || {
        players.made() == 1 && players.handle(0).state() == tape_player::PlayerState::Playing
    });
    let main = players.handle(0);

    catalog(crate::CatalogCommand::ShowRanking);
    let duel = wait_for(view.views.ranking.updates.clone(), |v| v.loaded)
        .duel
        .unwrap();
    let (left, right) = (duel.left.id.clone(), duel.right.id.clone());
    // Their files are decoded for their waveforms: a steady sine, loud
    // from start to end.
    let shown = wait_for(view.views.ranking.updates.clone(), |v| {
        let duel = v.duel.as_ref().unwrap();
        duel.left.waveform.is_some() && duel.right.waveform.is_some()
    });
    for track in [
        &shown.duel.as_ref().unwrap().left,
        &shown.duel.as_ref().unwrap().right,
    ] {
        let waveform = track.waveform.as_ref().unwrap();
        assert_eq!(waveform.len(), crate::WAVEFORM_BARS);
        assert_eq!(waveform.iter().max(), Some(&255));
        assert!(
            waveform[..crate::WAVEFORM_BARS - 1]
                .iter()
                .all(|bar| *bar > 200),
            "{waveform:?}"
        );
    }
    let previews = |view: &crate::RankingViewModel| {
        let duel = view.duel.as_ref().unwrap();
        (duel.left.preview, duel.right.preview)
    };

    let preview_of = |track: &tape_core::TrackId, at| crate::CatalogCommand::PreviewDuelTrack {
        track: track.clone(),
        at,
    };
    catalog(preview_of(&left, None));
    let shown = wait_for(view.views.ranking.updates.clone(), |v| previews(v).0.moving);
    assert!(!previews(&shown).1.moving);
    let preview = players.handle(1);
    assert_eq!(preview.current(), Some(op(&left)));
    assert_eq!(main.state(), tape_player::PlayerState::Paused);

    // A click on its bar: it plays from there.
    catalog(preview_of(&left, Some(400)));
    wait_for(view.views.ranking.updates.clone(), |v| {
        previews(v).0.ms == 400
    });
    assert_eq!(preview.position_ms(), 400);

    catalog(preview_of(&right, None));
    let shown = wait_for(view.views.ranking.updates.clone(), |v| previews(v).1.moving);
    let left_at = previews(&shown).0;
    assert!(left_at.ms >= 400 && !left_at.moving);
    assert_eq!(preview.current(), Some(op(&right)));
    assert_eq!(preview.position_ms(), 0);

    // Back to the first: it goes on from where it was.
    catalog(preview_of(&left, None));
    wait_for(view.views.ranking.updates.clone(), |v| previews(v).0.moving);
    assert_eq!(preview.current(), Some(op(&left)));
    assert_eq!(preview.position_ms(), left_at.ms);

    // The main player starting pauses the preview.
    dispatch(
        &view,
        crate::AppCommand::Playback(crate::PlaybackCommand::Resume),
    );
    wait_for(view.views.ranking.updates.clone(), |v| {
        !previews(v).0.moving
    });
    assert_eq!(preview.state(), tape_player::PlayerState::Paused);

    // The system pausing it (an output gone, the audio focus lost) pauses it.
    catalog(preview_of(&right, None));
    wait_for(view.views.ranking.updates.clone(), |v| previews(v).1.moving);
    preview.press(tape_player::Command::Pause);
    wait_for(view.views.ranking.updates.clone(), |v| {
        !previews(v).1.moving
    });

    // The player dies while playing: it is forgotten, the next preview
    // makes another.
    catalog(preview_of(&right, None));
    wait_for(view.views.ranking.updates.clone(), |v| previews(v).1.moving);
    preview.close_events();
    wait_for(view.views.ranking.updates.clone(), |v| {
        !previews(v).1.moving
    });
    catalog(preview_of(&right, None));
    until("another preview player", || {
        players.made() == 3 && players.handle(2).current() == Some(op(&right))
    });

    catalog(crate::CatalogCommand::StopDuelPreview);
    until("the preview to stop", || {
        players.handle(2).state() == tape_player::PlayerState::Stopped
    });
    assert_eq!(players.made(), 3);
}

#[test]
fn upcoming_duels_precompute_their_waveforms() {
    let dir = tempfile::tempdir().unwrap();
    let importer = Arc::new(TestImporter::default());
    let app = open_with_importer(dir.path(), Arc::clone(&importer));
    let view = app_with_library(&app);
    // 5 distinct audio files: 2 in the first duel, 2 in the precomputed next duel.
    let music = music(
        dir.path(),
        &[
            "sine.flac",
            "sine.mp3",
            "sine.wav",
            "sine.m4a",
            "sine-alac.m4a",
        ],
    );
    import(&view, &music, |import| import.imported == 5);
    let catalog = |command| dispatch(&view, crate::AppCommand::Catalog(command));

    catalog(crate::CatalogCommand::ShowRanking);
    let first = wait_for(view.views.ranking.updates.clone(), |v| {
        v.duel
            .as_ref()
            .is_some_and(|d| d.left.waveform.is_some() && d.right.waveform.is_some())
    })
    .duel
    .unwrap();
    // Background precomputation decodes the next duel's two tracks ahead of time.
    until("upcoming duel waveforms to precompute", || {
        importer
            .waveforms
            .load(std::sync::atomic::Ordering::Relaxed)
            >= 4
    });

    catalog(crate::CatalogCommand::DecideDuel {
        left: first.left.id.clone(),
        right: first.right.id.clone(),
        outcome: crate::DuelOutcome::Left,
    });
    // The very first view published for the second duel already has both waveforms.
    let second = wait_for(view.views.ranking.updates.clone(), |v| v.duels == 1)
        .duel
        .unwrap();
    assert!(second.left.waveform.is_some());
    assert!(second.right.waveform.is_some());
    assert_ne!(second.left.id, first.left.id);
    assert_ne!(second.left.id, first.right.id);
    assert_ne!(second.right.id, first.left.id);
    assert_ne!(second.right.id, first.right.id);
}

#[test]
fn a_playback_command_in_flight_does_not_hold_the_controller() {
    let dir = tempfile::tempdir().unwrap();
    let (release, gate) = std::sync::mpsc::channel();
    let players = Arc::new(GatedPlayers {
        players: SimPlayers::default(),
        gate: std::sync::Mutex::new(gate),
    });
    let (_app, view) = app_with_player_factory(dir.path(), players.clone());
    let all = rows(&view);

    // The play waits for its player: the worker holds it.
    play(&view, &all[0]);
    // The controller still answers: a catalog command is applied.
    dispatch(
        &view,
        crate::AppCommand::Catalog(full_library(GroupBy::Artist, false)),
    );
    wait_for(view.views.catalog.updates.clone(), |catalog| {
        matches!(catalog, crate::CatalogViewModel::Artists(_))
    });
    assert_eq!(players.players.made(), 0);

    release.send(()).unwrap();
    until("the player", || players.players.made() == 1);
}

#[test]
fn queued_play_keeps_the_source_captured_before_later_navigation() {
    let dir = tempfile::tempdir().unwrap();
    let (release, gate) = std::sync::mpsc::channel();
    let players = Arc::new(GatedPlayers {
        players: SimPlayers::default(),
        gate: std::sync::Mutex::new(gate),
    });
    let (_app, view) = app_with_player_factory(dir.path(), players.clone());
    let all = rows(&view);

    // Block the playback worker creating its first player. The second play
    // must capture the track listing even though it cannot execute yet.
    play(&view, &all[0]);
    dispatch(
        &view,
        crate::AppCommand::Playback(crate::PlaybackCommand::Play {
            version: catalog_version(&view),
            order: crate::Order::Canonic,
        }),
    );
    dispatch(
        &view,
        crate::AppCommand::Catalog(full_library(GroupBy::Artist, false)),
    );
    wait_for(view.views.catalog.updates.clone(), |catalog| {
        matches!(catalog, crate::CatalogViewModel::Artists(_))
    });
    assert_eq!(players.players.made(), 0);

    release.send(()).unwrap();
    let pending = wait_for(view.views.tracklist.updates.clone(), |t| {
        t.replacement.is_some()
    });
    let request_id = pending.replacement.unwrap();
    dispatch(
        &view,
        crate::AppCommand::Playback(crate::PlaybackCommand::ConfirmTracklistReplacement {
            request_id,
            replace: true,
        }),
    );
    let tracklist = wait_for(view.views.tracklist.updates.clone(), |t| {
        t.replacement.is_none() && t.head == Some(0)
    });
    assert_eq!(
        tracklist
            .rows
            .iter()
            .map(|r| r.id.clone())
            .collect::<Vec<_>>(),
        all.iter().map(|r| r.id.clone()).collect::<Vec<_>>()
    );
    assert_eq!(tracklist.total_count, 3);
}

#[test]
fn canonic_play_starts_at_the_beginning_not_at_the_visible_window() {
    let dir = tempfile::tempdir().unwrap();
    let (_app, view, players) = app_with_players(dir.path());
    let all = rows(&view);
    let version = catalog_version(&view);
    dispatch(
        &view,
        crate::AppCommand::Catalog(crate::CatalogCommand::SetRange {
            version,
            range: 1..2,
        }),
    );
    wait_for(view.views.catalog.updates.clone(), |catalog| {
        track_rows(catalog).len() == 1
    });
    dispatch(
        &view,
        crate::AppCommand::Playback(crate::PlaybackCommand::Play {
            version: catalog_version(&view),
            order: crate::Order::Canonic,
        }),
    );
    let tracklist = wait_for(view.views.tracklist.updates.clone(), |tracks| {
        tracks.total_count == 3
    });
    assert_eq!(tracklist.head, Some(0));
    assert_eq!(
        tracklist
            .rows
            .iter()
            .map(|row| row.id.clone())
            .collect::<Vec<_>>(),
        all.iter().map(|row| row.id.clone()).collect::<Vec<_>>()
    );
    until("the first track", || {
        players.made() == 1
            && players.handle(0).current()
                == Some(tape_core::ops::TrackId::try_from(&all[0].id).unwrap())
    });
}

#[test]
fn playing_a_panel_album_ignores_the_view_and_starts_at_the_track_asked() {
    let dir = tempfile::tempdir().unwrap();
    let (_app, view, players) = app_with_players(dir.path());
    // The listing shows tracks while an album is open beside it.
    let albums = {
        dispatch(
            &view,
            crate::AppCommand::Catalog(full_library(GroupBy::Album, false)),
        );
        wait_for(
            view.views.catalog.updates.clone(),
            |catalog| matches!(catalog, crate::CatalogViewModel::Albums(albums) if !albums.window.rows.is_empty()),
        )
    };
    let crate::CatalogViewModel::Albums(albums) = albums else {
        unreachable!()
    };
    let album = albums.window.rows.last().unwrap().id.clone();
    let open = crate::DetailViewModel::Album(open_album(&view, &album));
    dispatch(
        &view,
        crate::AppCommand::Catalog(full_library(GroupBy::Track, false)),
    );
    wait_for(view.views.catalog.updates.clone(), |catalog| {
        matches!(catalog, crate::CatalogViewModel::Tracks(_))
    });
    let expected: Vec<_> = open.tracks().collect();
    let first = expected[0];
    dispatch(
        &view,
        crate::AppCommand::Playback(crate::PlaybackCommand::PlayCollection(
            crate::Page::Album(album),
            crate::Order::StartingAt(first.id.clone()),
        )),
    );
    let tracklist = wait_for(view.views.tracklist.updates.clone(), |tracks| {
        tracks.total_count == expected.len()
    });
    assert_eq!(
        tracklist
            .rows
            .iter()
            .map(|row| row.id.clone())
            .collect::<Vec<_>>(),
        expected
            .iter()
            .map(|row| row.id.clone())
            .collect::<Vec<_>>()
    );
    until("the track", || {
        players.made() == 1
            && players.handle(0).current()
                == Some(tape_core::ops::TrackId::try_from(&first.id).unwrap())
    });
}

#[test]
fn a_track_click_after_random_play_returns_to_the_views_order() {
    let dir = tempfile::tempdir().unwrap();
    let (_app, view, _players) = app_with_players(dir.path());
    let all = rows(&view);
    dispatch(
        &view,
        crate::AppCommand::Playback(crate::PlaybackCommand::Play {
            version: catalog_version(&view),
            order: crate::Order::Random,
        }),
    );
    let random = wait_for(view.views.tracklist.updates.clone(), |tracks| {
        tracks.total_count == 3
    });
    assert_eq!(random.head, Some(0));
    let random_ids: Vec<_> = random.rows.iter().map(|row| row.id.clone()).collect();
    let mut ids = random_ids.clone();
    ids.sort_by(|a, b| a.0.cmp(&b.0));
    let mut expected: Vec<_> = all.iter().map(|row| row.id.clone()).collect();
    expected.sort_by(|a, b| a.0.cmp(&b.0));
    assert_eq!(ids, expected);

    play(&view, &all[1]);
    let pending = wait_for(view.views.tracklist.updates.clone(), |t| {
        t.replacement.is_some()
    });
    assert_eq!(
        pending
            .rows
            .iter()
            .map(|row| row.id.clone())
            .collect::<Vec<_>>(),
        random_ids,
        "prompt leaves the old order alone"
    );
    dispatch(
        &view,
        crate::AppCommand::Playback(crate::PlaybackCommand::ConfirmTracklistReplacement {
            request_id: pending.replacement.unwrap(),
            replace: true,
        }),
    );
    let clicked = wait_for(view.views.tracklist.updates.clone(), |t| {
        t.replacement.is_none() && t.head == Some(1)
    });
    assert_eq!(clicked.total_count, 3);
    assert_eq!(clicked.rows[0].id, all[0].id);
    assert_eq!(clicked.rows[1].id, all[1].id);
    assert_eq!(clicked.rows[2].id, all[2].id);
}

#[test]
fn albums_and_tags_can_be_queued_independently_of_the_current_view() {
    let dir = tempfile::tempdir().unwrap();
    let (app, view, _players) = app_with_players(dir.path());
    let all = rows(&view);
    let catalog = library_catalog(&app);
    let (album, album_ids, tag) = app.inner.runtime.block_on(async {
        let mut changes = Vec::new();
        for (index, row) in all.iter().enumerate() {
            let track = tape_core::ops::TrackId::try_from(&row.id).unwrap();
            changes.push(tape_core::ops::OperationKind::SetTrackField {
                track,
                value: tape_core::ops::TrackValue::Album(Some("Queue album".into())),
            });
            changes.push(tape_core::ops::OperationKind::SetTrackField {
                track,
                value: tape_core::ops::TrackValue::TrackNumber(Some((3 - index) as u32)),
            });
        }
        catalog.write(changes).await.unwrap();
        let album = catalog.track(&all[0].id).await.unwrap().unwrap().album_id;
        let album_ids: Vec<_> = all.iter().rev().map(|row| row.id.clone()).collect();
        let tag = catalog
            .create_tag("queue selection", test_cover())
            .await
            .unwrap();
        catalog
            .add_tag_to_tracks(&tag, &[all[2].id.clone(), all[0].id.clone()])
            .await
            .unwrap();
        (album, album_ids, tag)
    });
    play(&view, &all[0]);
    wait_for(view.views.tracklist.updates.clone(), |t| t.total_count == 3);
    dispatch(
        &view,
        crate::AppCommand::Catalog(full_library(GroupBy::Artist, false)),
    );
    dispatch(
        &view,
        crate::AppCommand::Playback(crate::PlaybackCommand::AddToQueue(
            crate::QueueSource::Albums(vec![album]),
        )),
    );
    dispatch(
        &view,
        crate::AppCommand::Playback(crate::PlaybackCommand::PlayNext(crate::QueueSource::Tag(
            tag,
        ))),
    );
    let expected: Vec<_> = [all[2].id.clone(), all[0].id.clone()]
        .into_iter()
        .chain(album_ids)
        .collect();
    wait_for(view.views.tracklist.updates.clone(), |tracks| {
        tracks.queue_len == expected.len()
    });
    assert_eq!(queued_ids(&view), expected);
}

fn last_error(view: &AppCommandView) -> Option<String> {
    view.views
        .status
        .updates
        .borrow()
        .last_error
        .clone()
        .map(|error| error.to_string())
}

#[test]
fn a_list_is_played_with_the_tracks_that_are_here_only() {
    let dir = tempfile::tempdir().unwrap();
    let (_app, view, players) = app_with_players(dir.path());
    let all = rows(&view);

    // One file disappears behind the app's back.
    let crate::FileStatus::Local(path) = all[1].file.clone() else {
        panic!("an imported track is local");
    };
    std::fs::remove_file(path).unwrap();
    view.commands
        .dispatch(crate::AppCommand::Catalog(
            crate::CatalogCommand::RefreshLibrary,
        ))
        .unwrap();
    wait_for(view.views.catalog.updates.clone(), |catalog| {
        track_rows(catalog)[1].file == crate::FileStatus::Missing
    });

    play(&view, &all[0]);
    until("the player to be given a window", || {
        players.made() == 1 && !players.handle(0).windows().is_empty()
    });
    let given: Vec<_> = players
        .handle(0)
        .items_given()
        .into_iter()
        .map(|item| tape_core::TrackId::from(item.track))
        .collect();
    assert!(given.contains(&all[0].id));
    assert!(given.contains(&all[2].id));
    assert!(!given.contains(&all[1].id));
    // The tracklist holds the two that are here.
    let tracklist = wait_for(view.views.tracklist.updates.clone(), |tracklist| {
        tracklist.total_count > 0
    });
    assert_eq!(tracklist.total_count, 2);
}

#[test]
fn playing_from_a_window_queues_the_whole_listing_in_its_order() {
    let dir = tempfile::tempdir().unwrap();
    let (_app, view, players) = app_with_players(dir.path());
    let full: Vec<tape_core::TrackId> = rows(&view).into_iter().map(|row| row.id).collect();
    assert_eq!(full.len(), 3);

    // The view model holds only a window of the listing.
    let version = catalog_version(&view);
    view.commands
        .dispatch(crate::AppCommand::Catalog(
            crate::CatalogCommand::SetRange {
                version,
                range: 0..2,
            },
        ))
        .unwrap();
    let window = wait_for(view.views.catalog.updates.clone(), |catalog| {
        track_rows(catalog).len() == 2
    });
    let window = track_rows(&window);
    assert_eq!(window[0].id, full[0]);
    assert_eq!(window[1].id, full[1]);

    play(&view, &window[1]);
    until("the player", || players.made() == 1);
    let tracklist = wait_for(view.views.tracklist.updates.clone(), |tracklist| {
        tracklist.total_count == 3
    });
    let queued: Vec<tape_core::TrackId> = tracklist.rows.iter().map(|row| row.id.clone()).collect();
    assert_eq!(queued, full);
    assert_eq!(tracklist.head, Some(1));
}

#[test]
fn a_track_that_is_not_here_is_neither_played_nor_queued() {
    let dir = tempfile::tempdir().unwrap();
    let (_app, view, players) = app_with_players(dir.path());
    let all = rows(&view);
    let crate::FileStatus::Local(path) = all[1].file.clone() else {
        panic!("an imported track is local");
    };
    std::fs::remove_file(path).unwrap();
    view.commands
        .dispatch(crate::AppCommand::Catalog(
            crate::CatalogCommand::RefreshLibrary,
        ))
        .unwrap();
    wait_for(view.views.catalog.updates.clone(), |catalog| {
        track_rows(catalog)[1].file == crate::FileStatus::Missing
    });

    let gone = all[1].id.clone();
    view.commands
        .dispatch(crate::AppCommand::Playback(crate::PlaybackCommand::Play {
            version: catalog_version(&view),
            order: crate::Order::StartingAt(gone.clone()),
        }))
        .unwrap();
    until("the refusal", || {
        last_error(&view).is_some_and(|error| error.contains("not on this device"))
    });
    // The other ways to play or queue it are refused the same way.
    for command in [
        crate::AppCommand::Playback(crate::PlaybackCommand::PlayNext(crate::QueueSource::Track(
            gone.clone(),
        ))),
        crate::AppCommand::Playback(crate::PlaybackCommand::AddToQueue(
            crate::QueueSource::Track(gone),
        )),
    ] {
        view.commands.dispatch(command).unwrap();
    }
    std::thread::sleep(Duration::from_millis(300));
    // No player was even made.
    assert_eq!(players.made(), 0);
}

#[test]
fn a_listen_is_recorded_when_a_track_has_been_heard() {
    let dir = tempfile::tempdir().unwrap();
    let (app, view, players) = app_with_players(dir.path());
    let catalog = library_catalog(&app);
    let all = rows(&view);

    play(&view, &all[0]);
    until("the player", || players.made() == 1);
    let id = all[0].id.clone();
    let listens = || {
        app.inner
            .runtime
            .block_on(catalog.track(&id))
            .unwrap()
            .unwrap()
            .listen_count
    };
    // Starting is not a listen, and nothing is written while playing.
    until("the player to play", || {
        players.handle(0).state() == tape_player::PlayerState::Playing
    });
    std::thread::sleep(Duration::from_millis(700));
    assert_eq!(listens(), 0);

    // The fixture lasts one second: half of it was heard. Pausing writes nothing.
    view.commands
        .dispatch(crate::AppCommand::Playback(
            crate::PlaybackCommand::TogglePlayback,
        ))
        .unwrap();
    until("the player to pause", || {
        players.handle(0).state() == tape_player::PlayerState::Paused
    });
    std::thread::sleep(Duration::from_millis(200));
    assert_eq!(listens(), 0);

    // Stopping ends the play and writes the listen once.
    view.commands
        .dispatch(crate::AppCommand::Playback(crate::PlaybackCommand::Stop))
        .unwrap();
    until("the listen", || listens() == 1);

    // Clearing pending tracks afterwards does not count the listen twice.
    view.commands
        .dispatch(crate::AppCommand::Playback(
            crate::PlaybackCommand::ClearTracklist,
        ))
        .unwrap();
    std::thread::sleep(Duration::from_millis(200));
    assert_eq!(listens(), 1);
}

#[test]
fn next_previous_and_seek_go_through() {
    let dir = tempfile::tempdir().unwrap();
    let (_app, view, players) = app_with_players(dir.path());
    let all = rows(&view);
    let op = |row: &crate::TrackRowViewModel| tape_core::ops::TrackId::try_from(&row.id).unwrap();

    play(&view, &all[0]);
    until("the player", || players.made() == 1);
    let sim = players.handle(0);
    until("the first track", || sim.current() == Some(op(&all[0])));

    view.commands
        .dispatch(crate::AppCommand::Playback(crate::PlaybackCommand::Skip))
        .unwrap();
    until("the next track", || sim.current() == Some(op(&all[1])));
    let second_player = wait_for(view.views.player.updates.clone(), |p| {
        p.as_ref()
            .is_some_and(|p| p.track_id.as_ref() == Some(&all[1].id))
    })
    .unwrap();

    view.commands
        .dispatch(crate::AppCommand::Playback(crate::PlaybackCommand::Seek {
            version: second_player.version,
            position_ms: 300,
        }))
        .unwrap();
    until("the seek", || sim.position_ms() == 300);

    view.commands
        .dispatch(crate::AppCommand::Playback(
            crate::PlaybackCommand::Previous,
        ))
        .unwrap();
    until("the previous track", || sim.current() == Some(op(&all[0])));
    let back_list = wait_for(view.views.tracklist.updates.clone(), |t| t.head == Some(0));

    // The tracklist: a click on the second entry plays it.
    view.commands
        .dispatch(crate::AppCommand::Playback(
            crate::PlaybackCommand::ActivateTracklistEntry {
                version: back_list.version,
                position: 1,
                play: true,
            },
        ))
        .unwrap();
    until("the entry", || sim.current() == Some(op(&all[1])));
}

#[test]
fn upcoming_tracklist_entries_can_be_swapped() {
    let dir = tempfile::tempdir().unwrap();
    let (_app, view, players) = app_with_players(dir.path());
    let all = rows(&view);

    play(&view, &all[0]);
    until("the player", || players.made() == 1);
    let tracklist = wait_for(view.views.tracklist.updates.clone(), |tracklist| {
        tracklist.total_count == 3
    });
    assert_eq!(tracklist.head, Some(0));
    let ids = |tracklist: &crate::TracklistViewModel| -> Vec<_> {
        tracklist.rows.iter().map(|row| row.id.clone()).collect()
    };
    let before = ids(&tracklist);

    // The current track does not move.
    view.commands
        .dispatch(crate::AppCommand::Playback(
            crate::PlaybackCommand::MoveTracklistEntry {
                version: tracklist.version,
                from: 0,
                to: 2,
                queued: false,
            },
        ))
        .unwrap();
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(ids(&view.views.tracklist.updates.borrow()), before);

    // Two upcoming entries do, and the view is republished.
    view.commands
        .dispatch(crate::AppCommand::Playback(
            crate::PlaybackCommand::MoveTracklistEntry {
                version: tracklist_version(&view),
                from: 1,
                to: 2,
                queued: false,
            },
        ))
        .unwrap();
    let after = wait_for(view.views.tracklist.updates.clone(), |tracklist| {
        ids(tracklist) != before
    });
    assert_eq!(
        ids(&after),
        vec![before[0].clone(), before[2].clone(), before[1].clone()]
    );
    assert_eq!(after.head, Some(0));
}

fn queued_ids(view: &AppCommandView) -> Vec<tape_core::TrackId> {
    let tracklist = view.views.tracklist.updates.borrow();
    let start = tracklist.head.map_or(0, |h| h + 1);
    let end = start + tracklist.queue_len;
    let vis_start = tracklist.visible_range.start;
    (start..end)
        .filter_map(|pos| {
            pos.checked_sub(vis_start)
                .and_then(|i| tracklist.rows.get(i))
        })
        .map(|row| row.id.clone())
        .collect()
}

fn dispatch(view: &AppCommandView, command: crate::AppCommand) {
    view.commands.dispatch(command).unwrap();
}

/// Plays the first track, queues the other two (play next goes first, add
/// to queue appends) and the third once more at the end. Returns the ids.
fn play_with_a_queue(
    view: &AppCommandView,
    players: &SimPlayers,
) -> (Vec<crate::TrackRowViewModel>, Vec<tape_core::TrackId>) {
    let all = rows(view);
    play(view, &all[0]);
    until("the player", || players.made() == 1);
    wait_for(view.views.tracklist.updates.clone(), |tracklist| {
        tracklist.total_count == 3
    });
    dispatch(
        view,
        crate::AppCommand::Playback(crate::PlaybackCommand::AddToQueue(
            crate::QueueSource::Track(all[2].id.clone()),
        )),
    );
    dispatch(
        view,
        crate::AppCommand::Playback(crate::PlaybackCommand::PlayNext(crate::QueueSource::Track(
            all[1].id.clone(),
        ))),
    );
    dispatch(
        view,
        crate::AppCommand::Playback(crate::PlaybackCommand::AddToQueue(
            crate::QueueSource::Track(all[0].id.clone()),
        )),
    );
    let expected = vec![all[1].id.clone(), all[2].id.clone(), all[0].id.clone()];
    wait_for(view.views.tracklist.updates.clone(), |tracklist| {
        tracklist.queue_len == 3
    });
    assert_eq!(queued_ids(view), expected);
    (all, expected)
}

#[test]
fn queued_tracks_show_in_the_order_they_will_play() {
    let dir = tempfile::tempdir().unwrap();
    let (_app, view, players) = app_with_players(dir.path());
    let (_all, expected) = play_with_a_queue(&view, &players);
    let tracklist = view.views.tracklist.updates.borrow().clone();
    assert_eq!(tracklist.queue_len, 3);
    assert_eq!(tracklist.total_count, 6);
    assert_eq!(queued_ids(&view), expected);
}

#[test]
fn activating_a_queued_entry_moves_head_without_reordering() {
    let dir = tempfile::tempdir().unwrap();
    let (_app, view, players) = app_with_players(dir.path());
    let (all, expected) = play_with_a_queue(&view, &players);
    let op = |row: &crate::TrackRowViewModel| tape_core::ops::TrackId::try_from(&row.id).unwrap();

    // Tape is [all[0]*, all[1](q), all[2](q), all[0](q), all[1], all[2]]; pos 2 is all[2].
    let before_rows: Vec<_> = view
        .views
        .tracklist
        .updates
        .borrow()
        .rows
        .iter()
        .map(|r| r.id.clone())
        .collect();
    dispatch(
        &view,
        crate::AppCommand::Playback(crate::PlaybackCommand::ActivateTracklistEntry {
            version: tracklist_version(&view),
            position: 2,
            play: true,
        }),
    );
    until("the queued track", || {
        players.handle(0).current() == Some(op(&all[2]))
    });
    let after = wait_for(view.views.tracklist.updates.clone(), |tracklist| {
        tracklist.head == Some(2) && tracklist.queue_len == 1
    });
    let after_rows: Vec<_> = after.rows.iter().map(|r| r.id.clone()).collect();
    assert_eq!(after_rows, before_rows);
    assert_eq!(queued_ids(&view), vec![expected[2].clone()]);

    // A position that does not exist does nothing.
    dispatch(
        &view,
        crate::AppCommand::Playback(crate::PlaybackCommand::ActivateTracklistEntry {
            version: after.version,
            position: 99,
            play: true,
        }),
    );
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(queued_ids(&view), vec![expected[2].clone()]);
    assert_eq!(players.handle(0).current(), Some(op(&all[2])));
}

#[test]
fn queued_entries_can_be_moved_removed_and_cleared() {
    let dir = tempfile::tempdir().unwrap();
    let (_app, view, players) = app_with_players(dir.path());
    let (_all, expected) = play_with_a_queue(&view, &players);

    // Queue occupies positions 1..4 (head = 0).
    dispatch(
        &view,
        crate::AppCommand::Playback(crate::PlaybackCommand::MoveTracklistEntry {
            version: tracklist_version(&view),
            from: 3,
            to: 1,
            queued: true,
        }),
    );
    let swapped = wait_for(view.views.tracklist.updates.clone(), |tracklist| {
        tracklist.rows.get(1).map(|row| &row.id) == Some(&expected[2])
    });
    assert_eq!(
        queued_ids(&view),
        vec![
            expected[2].clone(),
            expected[0].clone(),
            expected[1].clone()
        ]
    );

    // Out of range: nothing changes (and version does not bump).
    dispatch(
        &view,
        crate::AppCommand::Playback(crate::PlaybackCommand::MoveTracklistEntry {
            version: swapped.version,
            from: 1,
            to: 9,
            queued: true,
        }),
    );
    dispatch(
        &view,
        crate::AppCommand::Playback(crate::PlaybackCommand::RemoveTracklistEntry {
            version: swapped.version,
            position: 2,
        }),
    );
    wait_for(view.views.tracklist.updates.clone(), |tracklist| {
        tracklist.queue_len == 2
    });
    assert_eq!(
        queued_ids(&view),
        vec![expected[2].clone(), expected[1].clone()]
    );

    dispatch(
        &view,
        crate::AppCommand::Playback(crate::PlaybackCommand::ClearQueue),
    );
    wait_for(view.views.tracklist.updates.clone(), |tracklist| {
        tracklist.queue_len == 0
    });
    // The underlying source tracks remain.
    assert_eq!(view.views.tracklist.updates.borrow().total_count, 3);
}

#[test]
fn queue_commands_without_a_tracklist_are_dropped() {
    let dir = tempfile::tempdir().unwrap();
    let (app, view, players) = app_with_players(dir.path());
    let all = rows(&view);
    let (_, crate::tape::TapeState::App(state)) = app.current_session_state() else {
        panic!("expected app")
    };
    app.inner.runtime.block_on(async {
        crate::playback::handle(
            &state,
            crate::playback::PlaybackRequest::PlayNext(crate::QueueSource::Track(
                all[1].id.clone(),
            )),
        )
        .await
        .unwrap();
        crate::playback::handle(
            &state,
            crate::playback::PlaybackRequest::AddToQueue(crate::QueueSource::Track(
                all[1].id.clone(),
            )),
        )
        .await
        .unwrap();
        assert!(state.playback.tracklist(|t| t.is_empty()).await);
    });
    assert_eq!(players.made(), 0);
}

#[test]
fn a_dead_player_is_replaced_on_the_next_play() {
    let dir = tempfile::tempdir().unwrap();
    let (_app, view, players) = app_with_players(dir.path());
    let all = rows(&view);
    let op = |row: &crate::TrackRowViewModel| tape_core::ops::TrackId::try_from(&row.id).unwrap();

    play(&view, &all[0]);
    until("the player", || players.made() == 1);
    until("the first track", || {
        players.handle(0).current() == Some(op(&all[0]))
    });

    players.handle(0).close_events();
    // The view shows nothing playing.
    wait_for(view.views.player.updates.clone(), |player| {
        player
            .as_ref()
            .is_none_or(|player| player.state == crate::PlaybackState::Stopped)
    });

    play(&view, &all[2]);
    let pending = wait_for(view.views.tracklist.updates.clone(), |t| {
        t.replacement.is_some()
    });
    dispatch(
        &view,
        crate::AppCommand::Playback(crate::PlaybackCommand::ConfirmTracklistReplacement {
            request_id: pending.replacement.unwrap(),
            replace: true,
        }),
    );
    until("a new player", || players.made() == 2);
    until("the track to play", || {
        players.handle(1).current() == Some(op(&all[2]))
    });
}

#[test]
fn closing_a_library_flushes_the_current_listen_before_aborting_tasks() {
    let dir = tempfile::tempdir().unwrap();
    let (app, view, players) = app_with_players(dir.path());
    let catalog = library_catalog(&app);
    let all = rows(&view);
    play(&view, &all[0]);
    until("playing", || {
        players.made() == 1 && players.handle(0).state() == tape_player::PlayerState::Playing
    });
    std::thread::sleep(Duration::from_millis(700));
    app.enter_onboarding(app.device());
    let track = app
        .inner
        .runtime
        .block_on(catalog.track(&all[0].id))
        .unwrap()
        .unwrap();
    assert_eq!(track.listen_count, 1);
    assert_eq!(players.handle(0).state(), tape_player::PlayerState::Stopped);
}

#[test]
fn normal_quit_flushes_the_current_listen_while_the_catalog_is_open() {
    let dir = tempfile::tempdir().unwrap();
    let (app, view, players) = app_with_players(dir.path());
    let catalog = library_catalog(&app);
    let all = rows(&view);
    play(&view, &all[0]);
    until("playing", || {
        players.made() == 1 && players.handle(0).state() == tape_player::PlayerState::Playing
    });
    std::thread::sleep(Duration::from_millis(700));
    app.shutdown();
    let track = app
        .inner
        .runtime
        .block_on(catalog.track(&all[0].id))
        .unwrap()
        .unwrap();
    assert_eq!(track.listen_count, 1);
    app.shutdown();
    drop(app);
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    assert_eq!(
        runtime
            .block_on(catalog.track(&all[0].id))
            .unwrap()
            .unwrap()
            .listen_count,
        1
    );
}

#[test]
fn quit_during_a_library_transition_waits_for_the_old_library() {
    let dir = tempfile::tempdir().unwrap();
    let (app, view, players) = app_with_players(dir.path());
    let catalog = library_catalog(&app);
    let all = rows(&view);
    play(&view, &all[0]);
    until("playing", || {
        players.made() == 1 && players.handle(0).state() == tape_player::PlayerState::Playing
    });
    std::thread::sleep(Duration::from_millis(700));

    let transition_app = app.clone();
    let transition =
        std::thread::spawn(move || transition_app.enter_onboarding(transition_app.device()));
    // The old library is closing: its playback stopped first.
    until("the old library closing", || {
        players.handle(0).state() == tape_player::PlayerState::Stopped
    });
    app.shutdown();
    transition.join().unwrap();
    let track = app
        .inner
        .runtime
        .block_on(catalog.track(&all[0].id))
        .unwrap()
        .unwrap();
    assert_eq!(track.listen_count, 1);

    // Once quitting, no session is installed any more.
    let (session, _) = app.current_session_state();
    app.enter_onboarding(app.device());
    assert_eq!(app.current_session_state().0, session);
}

#[test]
fn dropping_the_app_flushes_before_shutting_down_its_runtime() {
    let dir = tempfile::tempdir().unwrap();
    let (app, view, players) = app_with_players(dir.path());
    let catalog = library_catalog(&app);
    let all = rows(&view);
    play(&view, &all[0]);
    until("playing", || {
        players.made() == 1 && players.handle(0).state() == tape_player::PlayerState::Playing
    });
    std::thread::sleep(Duration::from_millis(700));
    drop(app);
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    let track = runtime
        .block_on(catalog.track(&all[0].id))
        .unwrap()
        .unwrap();
    assert_eq!(track.listen_count, 1);
}

// ADR 0001, section 4, `AcquiredFiles`: the device reports the audio files it
// has.

fn open_library(app: &TapeApp) -> crate::Library {
    let (_, crate::tape::TapeState::App(state)) = app.current_session_state() else {
        panic!("expected the app");
    };
    state.library.clone()
}

fn plain_track(blob: u8) -> tape_core::ops::NewTrack {
    tape_core::ops::NewTrack {
        blob: tape_core::ops::BlobId([blob; 32]),
        size: 10,
        duration_seconds: 180,
        title: format!("Track {blob}"),
        artists: tape_core::TrackArtists::one("Artist"),
        album: None,
        album_artist: None,
        album_artist_sort_name: None,
        track_number: None,
        disc_number: None,
        year: None,
        lyrics: None,
        timed_lyrics: None,
        cover: None,
        loudness: None,
    }
}

fn blob_text(blob: u8) -> BlobId {
    BlobId([blob; 32])
}

/// A storage row for `blob`, whose file exists (a row for a file that is
/// not there is turned into `missing` when the views are read).
fn stored(dir: &Path, blob: u8, status: tape_storage::Status) -> tape_storage::StoredFile {
    std::fs::create_dir_all(dir).unwrap();
    let path = dir.join(format!("file-{blob}"));
    std::fs::write(&path, b"x").unwrap();
    tape_storage::StoredFile {
        blob: tape_core::ops::BlobId([blob; 32]),
        path,
        status,
        size: 10,
        image: None,
    }
}

/// The ids of the devices that reported having `blob`.
fn holders(app: &TapeApp, blob: &BlobId) -> Vec<tape_core::ops::DeviceId> {
    let catalog = open_library(app).catalog;
    let devices = app
        .inner
        .runtime
        .block_on(catalog.file_holders(blob))
        .unwrap();
    devices.into_iter().map(|device| device.id).collect()
}

fn unreported(app: &TapeApp) -> Vec<BlobId> {
    let catalog = open_library(app).catalog;
    app.inner
        .runtime
        .block_on(catalog.unreported_blobs())
        .unwrap()
}

/// Waits (longer than `until`: a sync is involved) for `condition`.
fn until_synced(what: &str, mut condition: impl FnMut() -> bool) {
    let started = std::time::Instant::now();
    while !condition() {
        assert!(
            started.elapsed() < Duration::from_secs(40),
            "timed out waiting for {what}"
        );
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// A library at `dir` with the tracks `tracks` (by blob byte), the storage
/// rows `rows` and the reports `reported`, all written while the app is
/// closed; then the app is opened on it.
fn reopened_with(
    dir: &Path,
    tracks: &[u8],
    rows: &[(u8, tape_storage::Status)],
    reported: &[u8],
) -> TapeApp {
    let app = open_with_storage(dir);
    app_with_library(&app);
    let library = open_library(&app);
    app.inner.runtime.block_on(async {
        library
            .catalog
            .register_tracks(tracks.iter().map(|blob| plain_track(*blob)).collect())
            .await
            .unwrap();
        let rows: Vec<_> = rows
            .iter()
            .map(|(blob, status)| stored(&dir.join("stored"), *blob, *status))
            .collect();
        library.files.record(&rows).await.unwrap();
        library
            .catalog
            .record_arrivals(
                Vec::new(),
                reported.iter().map(|blob| blob_text(*blob)).collect(),
            )
            .await
            .unwrap();
    });
    drop(library);
    drop(app);
    open_with_storage(dir)
}

#[test]
fn a_library_and_its_files_survive_the_data_folder_moving() {
    let dir = tempfile::tempdir().unwrap();
    let old = dir.path().join("old");
    let new = dir.path().join("new");
    let app = open_with_storage(&old);
    app_with_library(&app);
    let before = put(&app, 1, present(), false);
    drop(app);
    std::fs::rename(&old, &new).unwrap();

    let app = open_with_storage(&new);
    app_view(&app);
    let after = app
        .inner
        .runtime
        .block_on(
            app.device()
                .store
                .files
                .locate(tape_core::ops::BlobId([1; 32])),
        )
        .unwrap();
    assert_eq!(after, Some(new.join(before.strip_prefix(&old).unwrap())));
}

#[test]
fn an_imported_file_is_reported() {
    let dir = tempfile::tempdir().unwrap();
    let music = music(dir.path(), SIMPLE);
    let app = open_with_storage(&dir.path().join("app"));
    let view = app_with_library(&app);
    import(&view, &music, |import| import.imported == 2);

    assert!(unreported(&app).is_empty());
    let own = open_library(&app).catalog.device_id();
    let tracks = app
        .inner
        .runtime
        .block_on(
            open_library(&app)
                .catalog
                .tracks(tape_core::TrackQuery::new()),
        )
        .unwrap();
    assert_eq!(tracks.len(), 2);
    for track in tracks {
        assert_eq!(holders(&app, &track.blob_id), [own]);
    }
}

#[test]
fn a_downloaded_file_is_reported_and_the_others_learn_of_it() {
    let laptop_dir = tempfile::tempdir().unwrap();
    let album = music(laptop_dir.path(), SIMPLE);
    let phone_dir = tempfile::tempdir().unwrap();
    let laptop = open_networked(laptop_dir.path(), "Laptop");
    let phone = open_networked(phone_dir.path(), "Phone");
    let (laptop_view, phone_view) = create_and_join(&laptop, &phone);
    import(&laptop_view, &album, |import| import.imported == 2);
    let laptop_id = open_library(&laptop).catalog.device_id();
    let phone_id = open_library(&phone).catalog.device_id();
    let tracks = || {
        phone
            .inner
            .runtime
            .block_on(
                open_library(&phone)
                    .catalog
                    .tracks(tape_core::TrackQuery::new()),
            )
            .unwrap()
    };
    until_synced("the tracks on the phone", || tracks().len() == 2);
    // Known from the laptop's report, not from a download.
    until_synced("the laptop's reports on the phone", || {
        tracks()
            .iter()
            .all(|track| holders(&phone, &track.blob_id) == [laptop_id])
    });
    // Not on the phone: nothing to report.
    assert!(unreported(&phone).is_empty());
    // The UI lists the members that reported the file, not this device.
    // The names of the members a row reports.
    fn reported_names(row: &crate::TrackRowViewModel) -> Vec<&str> {
        row.reported_on
            .iter()
            .map(|holder| holder.name.as_str())
            .collect()
    }
    until_reported("the laptop on the phone's rows", &phone_view, |rows| {
        rows.len() == 2
            && rows.iter().all(|row| {
                reported_names(row) == ["Laptop"]
                    && row.reported_on[0].device_id == crate::tape::device_text(laptop_id)
            })
    });

    phone_view
        .commands
        .dispatch(crate::AppCommand::Files(crate::FileCommand::Download(
            crate::DownloadScope::Library,
        )))
        .unwrap();
    let both = |app: &TapeApp| {
        tracks().iter().all(|track| {
            let mut found = holders(app, &track.blob_id);
            found.sort();
            let mut expected = vec![laptop_id, phone_id];
            expected.sort();
            found == expected
        })
    };
    until_synced("the phone's reports", || both(&phone));
    assert!(unreported(&phone).is_empty());
    until_synced("the phone's reports on the laptop", || both(&laptop));

    // A row of a file on this device names no one: no view uses them then.
    until_reported("the phone's own rows", &phone_view, |rows| {
        rows.len() == 2 && rows.iter().all(|row| row.reported_on.is_empty())
    });
    until_reported("the laptop's own rows", &laptop_view, |rows| {
        rows.len() == 2 && rows.iter().all(|row| row.reported_on.is_empty())
    });

    // A file nobody reported has no names.
    let library = open_library(&phone);
    phone
        .inner
        .runtime
        .block_on(library.catalog.register_tracks(vec![plain_track(9)]))
        .unwrap();
    until_reported("an unreported file", &phone_view, |rows| {
        rows.len() == 3
            && rows
                .iter()
                .any(|row| row.file == crate::FileStatus::Remote && row.reported_on.is_empty())
    });

    // A member that leaves is no longer named.
    laptop_view
        .commands
        .dispatch(crate::AppCommand::Devices(
            crate::DeviceCommand::RemoveDevice {
                device_id: crate::tape::device_text(phone_id),
            },
        ))
        .unwrap();
    until_reported("the removed phone", &laptop_view, |rows| {
        rows.len() == 2 && rows.iter().all(|row| !reported_by(&laptop, row, phone_id))
    });
}

/// Refreshes the catalog view until its rows satisfy `condition`.
fn until_reported(
    what: &str,
    view: &AppCommandView,
    condition: impl Fn(&[crate::TrackRowViewModel]) -> bool,
) {
    until_synced(what, || {
        view.commands
            .dispatch(crate::AppCommand::Catalog(
                crate::CatalogCommand::RefreshLibrary,
            ))
            .unwrap();
        condition(&rows(view))
    });
}

#[test]
fn files_the_storage_has_are_reported_when_the_library_opens() {
    use tape_storage::Status;
    let dir = tempfile::tempdir().unwrap();
    // 1: present; 2: no row; 3: missing.
    let app = reopened_with(
        dir.path(),
        &[1, 2, 3],
        &[(1, Status::Present), (3, Status::Missing)],
        &[],
    );
    let own = open_library(&app).catalog.device_id();
    until("the catch-up", || !holders(&app, &blob_text(1)).is_empty());
    assert_eq!(holders(&app, &blob_text(1)), [own]);
    // Written in one batch, so the others would be there if they were to be.
    assert!(holders(&app, &blob_text(2)).is_empty());
    assert!(holders(&app, &blob_text(3)).is_empty());
    // Only 1 is on the device.
    assert!(unreported(&app).is_empty());
}

#[test]
fn a_reported_file_that_goes_missing_stays_reported() {
    use tape_storage::Status;
    let dir = tempfile::tempdir().unwrap();
    // 1: reported, now missing; 2: present, the sign that the catch-up ran.
    let app = reopened_with(
        dir.path(),
        &[1, 2],
        &[(1, Status::Missing), (2, Status::Present)],
        &[1],
    );
    // Both conditions: reads share the connection of the write, so they can
    // see its transaction half applied.
    until("the catch-up", || {
        !holders(&app, &blob_text(2)).is_empty() && unreported(&app).is_empty()
    });
    assert_eq!(holders(&app, &blob_text(1)).len(), 1);
}

#[test]
fn a_file_of_another_library_is_not_reported() {
    use tape_storage::Status;
    let dir = tempfile::tempdir().unwrap();
    // 9 is on the device, but no track of this library uses it.
    let app = reopened_with(
        dir.path(),
        &[1],
        &[(1, Status::Present), (9, Status::Present)],
        &[],
    );
    until("the catch-up", || !holders(&app, &blob_text(1)).is_empty());
    assert!(holders(&app, &blob_text(9)).is_empty());
}

#[test]
fn asking_for_a_download_reports_the_files_already_here() {
    use tape_storage::Status;
    let dir = tempfile::tempdir().unwrap();
    let app = open_with_storage(dir.path());
    let view = app_with_library(&app);
    let library = open_library(&app);
    // Without a network: the request fails, after reporting.
    let (track, _) = app.inner.runtime.block_on(async {
        let ids = library
            .catalog
            .register_tracks(vec![plain_track(1)])
            .await
            .unwrap();
        library
            .files
            .record(&[stored(&dir.path().join("stored"), 1, Status::Present)])
            .await
            .unwrap();
        (ids[0].clone(), ())
    });
    // Written behind the app's back: the library does not know it is here.
    assert!(unreported(&app).is_empty());

    view.commands
        .dispatch(crate::AppCommand::Files(crate::FileCommand::Download(
            crate::DownloadScope::Track(track),
        )))
        .unwrap();
    until("the report", || !holders(&app, &blob_text(1)).is_empty());
    assert!(unreported(&app).is_empty());
}

// docs/decisions/0005-downloads.md, section 3: the "on this device" filter.

/// Four tracks: Blue (Artist, album Disc) and Red (Artist, no album) have
/// their file on this device; Green (Other, album Disc) and Yellow (Artist,
/// album Far) do not.
fn app_with_two_local_tracks() -> (TempDir, TapeApp, AppCommandView) {
    let dir = tempfile::tempdir().unwrap();
    let app = open_with_storage(dir.path());
    let view = app_with_library(&app);
    let library = open_library(&app);
    let track = |blob: u8, title: &str, artist: &str, album: Option<&str>| {
        let mut track = plain_track(blob);
        track.title = title.to_owned();
        track.artists = tape_core::TrackArtists::one(artist);
        track.album = album.map(str::to_owned);
        // An album is by its album artist: Disc is one album for Blue and Green.
        track.album_artist = album.map(|_| "Artist".to_owned());
        track
    };
    app.inner.runtime.block_on(async {
        library
            .catalog
            .register_tracks(vec![
                track(1, "Blue", "Artist", Some("Disc")),
                track(2, "Green", "Other", Some("Disc")),
                track(3, "Red", "Artist", None),
                track(4, "Yellow", "Artist", Some("Far")),
            ])
            .await
            .unwrap();
        library
            .catalog
            .record_arrivals(Vec::new(), vec![blob_text(1), blob_text(3)])
            .await
            .unwrap();
    });
    (dir, app, view)
}

fn titles_shown(catalog: &crate::CatalogViewModel) -> Vec<String> {
    let mut titles: Vec<_> = track_rows(catalog)
        .into_iter()
        .map(|row| row.title)
        .collect();
    titles.sort();
    titles
}

/// The number of tracks the tracks listing says it has.
fn tracks_total(catalog: &crate::CatalogViewModel) -> Option<usize> {
    match catalog {
        crate::CatalogViewModel::Tracks(view) => Some(view.window.metadata.total_count),
        _ => None,
    }
}

#[test]
fn the_local_filter_shows_the_tracks_on_this_device() {
    let (_dir, _app, view) = app_with_two_local_tracks();
    let catalog = view.views.catalog.updates.clone();
    dispatch(
        &view,
        crate::AppCommand::Catalog(crate::CatalogCommand::RefreshLibrary),
    );
    wait_for(catalog.clone(), |shown| tracks_total(shown) == Some(4));

    dispatch(
        &view,
        crate::AppCommand::Catalog(crate::CatalogCommand::SetLocalOnly(true)),
    );
    let shown = wait_for(catalog.clone(), |shown| tracks_total(shown) == Some(2));
    assert_eq!(titles_shown(&shown), ["Blue", "Red"]);
    // Catalog and tags publish independently; wait for both views.
    wait_for(view.views.tags.updates.clone(), |tags| tags.local_only);

    // Off, every track is back.
    dispatch(
        &view,
        crate::AppCommand::Catalog(crate::CatalogCommand::SetLocalOnly(false)),
    );
    let shown = wait_for(catalog, |shown| tracks_total(shown) == Some(4));
    assert_eq!(titles_shown(&shown), ["Blue", "Green", "Red", "Yellow"]);
    wait_for(view.views.tags.updates.clone(), |tags| !tags.local_only);
}

#[test]
fn the_search_palette_publishes_artists_albums_and_tracks_for_its_query() {
    let (_dir, _app, view) = app_with_two_local_tracks();
    let palette = view.views.search_palette.updates.clone();

    dispatch(
        &view,
        crate::AppCommand::Catalog(crate::CatalogCommand::SearchPalette("blu".to_owned())),
    );
    let found = wait_for(palette.clone(), |found| found.query == "blu");
    assert!(matches!(
        found.results.as_slice(),
        [crate::SearchResultViewModel::Track(track)] if track.title == "Blue"
    ));

    dispatch(
        &view,
        crate::AppCommand::Catalog(crate::CatalogCommand::SearchPalette("disc".to_owned())),
    );
    let found = wait_for(palette.clone(), |found| found.query == "disc");
    let albums: Vec<_> = found
        .results
        .iter()
        .filter_map(|hit| match hit {
            crate::SearchResultViewModel::Album(album) => Some(album),
            _ => None,
        })
        .collect();
    assert_eq!(albums.len(), 1);
    assert_eq!(albums[0].title, "Disc");
    assert_eq!(albums[0].artist, "Artist");

    dispatch(
        &view,
        crate::AppCommand::Catalog(crate::CatalogCommand::SearchPalette("other".to_owned())),
    );
    let found = wait_for(palette.clone(), |found| found.query == "other");
    let artists: Vec<_> = found
        .results
        .iter()
        .filter_map(|hit| match hit {
            crate::SearchResultViewModel::Artist(artist) => Some(artist.name.as_str()),
            _ => None,
        })
        .collect();
    let tracks: Vec<_> = found
        .results
        .iter()
        .filter_map(|hit| match hit {
            crate::SearchResultViewModel::Track(track) => Some(track.title.as_str()),
            _ => None,
        })
        .collect();
    assert_eq!(artists, ["Other"]);
    assert_eq!(tracks.len(), 1);

    dispatch(
        &view,
        crate::AppCommand::Catalog(crate::CatalogCommand::SearchPalette(String::new())),
    );
    let found = wait_for(palette, |found| found.query.is_empty());
    assert!(found.results.is_empty());
}

#[test]
fn the_search_palette_records_and_clears_recent_search_history() {
    let (_dir, _app, view) = app_with_two_local_tracks();
    let palette = view.views.search_palette.updates.clone();

    dispatch(
        &view,
        crate::AppCommand::Catalog(crate::CatalogCommand::SearchPalette("blu".to_owned())),
    );
    let found = wait_for(palette.clone(), |found| found.query == "blu");
    let crate::SearchResultViewModel::Track(track) = &found.results[0] else {
        panic!("expected track result");
    };
    let track_id = track.id.clone();
    let artist_id = track.artists[0].id.clone();
    let album_id = track.album_id.clone();

    dispatch(
        &view,
        crate::AppCommand::Catalog(crate::CatalogCommand::RecordSearchHistory(
            crate::SearchItem::Artist(artist_id.clone()),
        )),
    );
    dispatch(
        &view,
        crate::AppCommand::Catalog(crate::CatalogCommand::RecordSearchHistory(
            crate::SearchItem::Album(album_id.clone()),
        )),
    );
    dispatch(
        &view,
        crate::AppCommand::Catalog(crate::CatalogCommand::RecordSearchHistory(
            crate::SearchItem::Track(track_id.clone()),
        )),
    );

    let updated = wait_for(palette.clone(), |found| found.history.len() == 3);
    assert!(matches!(
        &updated.history[0],
        crate::SearchResultViewModel::Track(t) if t.id == track_id
    ));
    assert!(matches!(
        &updated.history[1],
        crate::SearchResultViewModel::Album(a) if a.id == album_id
    ));
    assert!(matches!(
        &updated.history[2],
        crate::SearchResultViewModel::Artist(a) if a.id == artist_id
    ));

    dispatch(
        &view,
        crate::AppCommand::Catalog(crate::CatalogCommand::ClearSearchHistory),
    );
    let cleared = wait_for(palette, |found| found.history.is_empty());
    assert!(cleared.history.is_empty());
}

#[test]
fn the_album_listing_tells_an_empty_library_from_tracks_without_albums() {
    let dir = tempfile::tempdir().unwrap();
    let app = open_with_storage(dir.path());
    let sessions = app.watch_session();
    let StateView::Onboarding(onboarding) = app.view_state() else {
        panic!("a fresh app should start in onboarding mode");
    };
    onboarding
        .commands
        .dispatch(OnboardingCommand::CreateLibrary {
            name: "Test library".to_owned(),
        })
        .unwrap();
    wait_for(sessions, |session| session.mode == TapeMode::App);
    let StateView::App(view) = app.view_state() else {
        panic!("expected the app");
    };
    let albums = |shown: &crate::CatalogViewModel| match shown {
        crate::CatalogViewModel::Albums(view) => {
            Some((view.window.metadata.total_count, view.library_is_empty))
        }
        _ => None,
    };
    let catalog = view.views.catalog.updates.clone();
    dispatch(
        &view,
        crate::AppCommand::Catalog(crate::CatalogCommand::RefreshLibrary),
    );
    wait_for(catalog.clone(), |shown| albums(shown) == Some((0, true)));

    // An album-less track appears under its virtual album.
    let library = open_library(&app);
    app.inner
        .runtime
        .block_on(library.catalog.register_tracks(vec![plain_track(1)]))
        .unwrap();
    dispatch(
        &view,
        crate::AppCommand::Catalog(crate::CatalogCommand::RefreshLibrary),
    );
    let shown = wait_for(catalog.clone(), |shown| albums(shown) == Some((1, false)));
    let crate::CatalogViewModel::Albums(shown) = shown else {
        unreachable!()
    };
    assert_eq!(shown.window.rows[0].title, "Unknown album");
    let album_id = shown.window.rows[0].id.clone();
    let page = open_album(&view, &album_id);
    assert_eq!(page.name, "Unknown album");
    assert_eq!(page.tracks.len(), 1);
    assert_eq!(page.tracks[0].title, "Track 1");
}

/// An album page shows a disc apart, with its cover when it is not the
/// album's; an album of one disc shows none.
#[test]
fn an_album_page_lists_its_discs() {
    let dir = tempfile::tempdir().unwrap();
    let app = open_with_storage(dir.path());
    let view = app_with_library(&app);
    let cover_a = real_file(&app, b"cover a", true);
    let cover_b = real_file(&app, b"cover b", true);
    let track = |blob: u8, album: &str, disc: Option<u32>| {
        let mut track = plain_track(blob);
        track.album = Some(album.to_owned());
        track.album_artist = Some("Artist".to_owned());
        track.disc_number = disc;
        track.track_number = Some(1);
        track
    };
    let with_cover = |mut track: tape_core::ops::NewTrack, blob| {
        track.cover = Some(tape_core::ops::Cover { blob, size: 7 });
        track
    };
    let library = open_library(&app);
    app.inner
        .runtime
        .block_on(library.catalog.register_tracks(vec![
            with_cover(track(1, "Two", Some(1)), cover_a),
            with_cover(track(2, "Two", Some(1)), cover_a),
            with_cover(track(3, "Two", Some(2)), cover_b),
            with_cover(track(4, "One", Some(1)), cover_a),
            with_cover(track(5, "One", Some(1)), cover_a),
        ]))
        .unwrap();
    let open = |title: &str| {
        let album = app
            .inner
            .runtime
            .block_on(library.catalog.tracks(tape_core::TrackQuery::new()))
            .unwrap()
            .into_iter()
            .find(|track| track.album.as_deref() == Some(title))
            .map(|track| track.album_id)
            .unwrap();
        open_album(&view, &album)
    };

    let two = open("Two");
    assert_eq!(two.tracks.len(), 3);
    assert_eq!(two.discs.len(), 2);
    assert_eq!(
        (two.discs[0].number, two.discs[0].tracks.clone()),
        (Some(1), 0..2)
    );
    assert_eq!(
        (two.discs[1].number, two.discs[1].tracks.clone()),
        (Some(2), 2..3)
    );
    assert_eq!(two.tracks[2].disc_number, Some(2));
    assert!(open("One").discs.is_empty());
}

#[test]
fn an_artist_page_sorts_albums_by_album_year() {
    let dir = tempfile::tempdir().unwrap();
    let app = open_with_storage(dir.path());
    let view = app_with_library(&app);
    let track = |blob: u8, album: &str, album_artist: &str, year: Option<u32>, number: u32| {
        let mut track = plain_track(blob);
        track.artists = tape_core::TrackArtists::one("Artist");
        track.album_artist = Some(album_artist.to_owned());
        track.album = Some(album.to_owned());
        track.year = year;
        track.track_number = Some(number);
        track
    };
    let library = open_library(&app);
    app.inner
        .runtime
        .block_on(library.catalog.register_tracks(vec![
            track(1, "Alpha", "Artist", Some(2020), 1),
            track(2, "Gamma", "Artist", Some(2005), 1),
            track(3, "Zeta", "Artist", Some(1998), 1),
            // Two distinct albums with the same year and title (different album artists)
            // must stay grouped contiguously in both display and playback order.
            track(4, "Beta", "Comp A", Some(2005), 1),
            track(5, "Beta", "Comp B", Some(2005), 1),
            track(6, "Beta", "Comp A", Some(2005), 2),
            track(7, "Beta", "Comp B", Some(2005), 2),
        ]))
        .unwrap();
    let artist_id = app
        .inner
        .runtime
        .block_on(library.catalog.tracks(tape_core::TrackQuery::new()))
        .unwrap()[0]
        .artist_ids()
        .remove(0);
    let page = open_artist(&view, &artist_id);
    let ordered: Vec<_> = page
        .albums
        .iter()
        .map(|album| (album.name.as_str(), album.year, album.tracks.len()))
        .collect();
    assert_eq!(
        ordered,
        [
            ("Alpha", Some(2020), 1),
            ("Beta", Some(2005), 2),
            ("Beta", Some(2005), 2),
            ("Gamma", Some(2005), 1),
            ("Zeta", Some(1998), 1),
        ]
    );
    // Playback order must match the grouped display order without interleaving the two "Beta" albums.
    let displayed_ids: Vec<_> = page
        .albums
        .iter()
        .flat_map(|album| album.tracks.iter().map(|t| t.id.clone()))
        .collect();
    let playback_ids = app
        .inner
        .runtime
        .block_on(library.catalog.track_ids(crate::catalog::collection_tracks(
            &crate::Page::Artist(artist_id),
        )))
        .unwrap();
    assert_eq!(playback_ids, displayed_ids);
}

#[test]
fn the_local_filter_narrows_albums_and_artists_but_not_their_pages() {
    let (_dir, app, view) = app_with_two_local_tracks();
    let catalog = view.views.catalog.updates.clone();
    let albums = |shown: &crate::CatalogViewModel| match shown {
        crate::CatalogViewModel::Albums(view) => Some(view.window.metadata.total_count),
        _ => None,
    };
    let artists = |shown: &crate::CatalogViewModel| match shown {
        crate::CatalogViewModel::Artists(view) => Some(view.window.metadata.total_count),
        _ => None,
    };

    dispatch(
        &view,
        crate::AppCommand::Catalog(crate::CatalogCommand::SetLocalOnly(true)),
    );
    let by_album = || crate::AppCommand::Catalog(full_library(GroupBy::Album, true));
    dispatch(&view, by_album());
    wait_for(catalog.clone(), |shown| albums(shown) == Some(2));
    dispatch(
        &view,
        crate::AppCommand::Catalog(full_library(GroupBy::Artist, true)),
    );
    wait_for(catalog.clone(), |shown| artists(shown) == Some(1));
    dispatch(&view, by_album());

    // The pages list what is missing too.
    let library = open_library(&app);
    let disc = app
        .inner
        .runtime
        .block_on(library.catalog.tracks(tape_core::TrackQuery::new()))
        .unwrap()
        .into_iter()
        .find(|track| track.title == "Blue")
        .map(|track| track.album_id)
        .unwrap();
    let page = open_album(&view, &disc);
    let mut page_titles: Vec<_> = page.tracks.iter().map(|row| row.title.clone()).collect();
    page_titles.sort();
    assert_eq!(page_titles, ["Blue", "Green"]);

    let other = tape_core::ArtistId::from("artist:Other");
    let page = open_artist(&view, &other);
    assert_eq!(
        page.albums
            .iter()
            .map(|album| album.tracks.len())
            .sum::<usize>(),
        1
    );

    // With the pages closed the filter still holds; off, the lists grow.
    dispatch(
        &view,
        crate::AppCommand::Catalog(crate::CatalogCommand::CloseAll(crate::StackId::Desktop)),
    );
    wait_for(catalog.clone(), |shown| albums(shown) == Some(2));
    dispatch(
        &view,
        crate::AppCommand::Catalog(crate::CatalogCommand::SetLocalOnly(false)),
    );
    wait_for(catalog, |shown| albums(shown) == Some(3));
}

/// Leave the library and wait until the app is back in onboarding.
fn leave(app: &TapeApp, view: &AppCommandView) {
    let sessions = app.watch_session();
    view.commands
        .dispatch(crate::AppCommand::LeaveLibrary)
        .unwrap();
    wait_for(sessions, |session| session.mode == TapeMode::Onboarding);
    // The controller handles one command at a time: this one, refused,
    // answers after leaving (and its cleanup) is over.
    let StateView::Onboarding(onboarding) = app.view_state() else {
        panic!("expected onboarding mode");
    };
    onboarding
        .commands
        .dispatch(OnboardingCommand::CreateLibrary {
            name: " ".to_owned(),
        })
        .unwrap();
    wait_for(onboarding.views.status.updates, |status| {
        status.last_error.is_some()
    });
}

#[test]
fn a_device_that_leaves_is_in_onboarding_and_stays_there_after_a_restart() {
    let dir = tempfile::tempdir().unwrap();
    let app = open_with_storage(dir.path());
    let sessions = app.watch_session();
    let StateView::Onboarding(onboarding) = app.view_state() else {
        panic!("a fresh app should start in onboarding mode");
    };
    onboarding
        .commands
        .dispatch(OnboardingCommand::CreateLibrary {
            name: "Test library".to_owned(),
        })
        .unwrap();
    wait_for(sessions, |session| session.mode == TapeMode::App);
    let StateView::App(view) = app.view_state() else {
        panic!("expected the app");
    };
    let db_path = open_library(&app).info.db_path.clone();

    leave(&app, &view);
    assert!(matches!(app.view_state(), StateView::Onboarding(_)));
    // The library's database is deleted with its folder.
    assert!(!db_path.exists());
    assert!(!db_path.parent().unwrap().exists());
    drop(view);
    drop(app);

    let reopened = open_with_storage(dir.path());
    assert_eq!(reopened.mode(), TapeMode::Onboarding);
}

#[test]
fn the_other_device_sees_the_one_that_left_as_removed() {
    let laptop_dir = tempfile::tempdir().unwrap();
    let phone_dir = tempfile::tempdir().unwrap();
    let laptop = open_networked(laptop_dir.path(), "Laptop");
    let phone = open_networked(phone_dir.path(), "Phone");
    let (laptop_view, phone_view) = create_and_join(&laptop, &phone);
    wait_for(laptop_view.views.library_info.updates.clone(), |info| {
        members(info) == ["Laptop", "Phone"]
    });

    // A change of the phone that has not reached the laptop yet goes out
    // with the removal.
    phone_view
        .commands
        .dispatch(crate::AppCommand::Tags(crate::TagCommand::CreateTag {
            name: "last".to_owned(),
            with: None,
        }))
        .unwrap();
    leave(&phone, &phone_view);

    wait_for(laptop_view.views.library_info.updates.clone(), |info| {
        members(info) == ["Laptop"]
    });
    wait_for(laptop_view.views.tags.updates.clone(), |tags| {
        tag_names(tags) == ["jazz", "last"]
    });
    let records = phone
        .inner
        .runtime
        .block_on(phone.device().store.libraries())
        .unwrap();
    assert!(records.is_empty());
}

#[test]
fn learning_own_removal_wipes_the_library() {
    let dir = tempfile::tempdir().unwrap();
    let app = open_networked(dir.path(), "Laptop");
    let view = app_with_library(&app);
    let library = open_library(&app);
    let path = library.info.db_path.clone();
    app.inner
        .runtime
        .block_on(library.catalog.remove_device(library.device_id()))
        .unwrap();
    drop(library);
    wait_for(app.watch_session(), |session| {
        session.mode == TapeMode::Onboarding
    });
    until("removed library deleted", || !path.exists());
    drop(view);
    drop(app);
    let reopened = open_networked(dir.path(), "Laptop");
    assert_eq!(reopened.mode(), TapeMode::Onboarding);
}

#[test]
fn leaving_with_a_member_that_cannot_be_reached_ends_within_the_deadline() {
    use tape_network::lan::Peers;

    let laptop_dir = tempfile::tempdir().unwrap();
    let phone_dir = tempfile::tempdir().unwrap();
    let laptop = open_networked(laptop_dir.path(), "Laptop");
    let phone = open_networked(phone_dir.path(), "Phone");
    let (laptop_view, phone_view) = create_and_join(&laptop, &phone);
    wait_for(laptop_view.views.library_info.updates.clone(), |info| {
        members(info) == ["Laptop", "Phone"]
    });
    // The phone goes away, and the laptop only knows an address that does
    // not answer.
    let phone_peer = phone.device().identity.peer_id();
    drop(phone_view);
    drop(phone);
    laptop
        .device()
        .network
        .as_ref()
        .unwrap()
        .peers
        .remember_address(
            &phone_peer,
            std::net::SocketAddr::from(([10, 255, 255, 1], 9)),
        );

    let started = std::time::Instant::now();
    leave(&laptop, &laptop_view);
    assert!(started.elapsed() < Duration::from_secs(8));
    assert_eq!(laptop.mode(), TapeMode::Onboarding);
}

/// A file in the app's folders for `blob` (its cover if `cover`), with its
/// storage row.
fn put(app: &TapeApp, blob: u8, status: tape_storage::Status, cover: bool) -> PathBuf {
    let paths = app.inner.services.library_storage.as_ref();
    let path = if cover {
        paths.artwork_original_path(&blob_text(blob), None)
    } else {
        paths.audio_path(&blob_text(blob), None)
    };
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    if status != tape_storage::Status::Missing {
        std::fs::write(&path, b"x").unwrap();
    }
    let row = tape_storage::StoredFile {
        blob: tape_core::ops::BlobId([blob; 32]),
        path: path.clone(),
        status,
        size: 1,
        image: None,
    };
    app.inner
        .runtime
        .block_on(app.device().store.files.record(&[row]))
        .unwrap();
    path
}

fn has_row(app: &TapeApp, blob: u8) -> bool {
    app.inner
        .runtime
        .block_on(
            app.device()
                .store
                .files
                .get(tape_core::ops::BlobId([blob; 32])),
        )
        .unwrap()
        .is_some()
}

/// Another library recorded on the device, with live tracks using `blobs`.
/// `None` for the database leaves it unreadable.
fn record_other_library(
    app: &TapeApp,
    blobs: &[u8],
    database: Option<&[u8]>,
) -> Option<crate::Library> {
    let store = &app.device().store;
    let id = tape_core::LibraryId(uuid::Uuid::new_v4().to_string());
    let device = tape_core::ops::DeviceId(7);
    let path = store.library_db_path(&id, device).unwrap();
    let info = app
        .inner
        .runtime
        .block_on(store.create(crate::CreateLibraryInput {
            name: "Other".to_owned(),
            db_path: path.clone(),
            library_id: id,
        }))
        .unwrap();
    if let Some(garbage) = database {
        std::fs::write(&path, garbage).unwrap();
        return None;
    }
    let library = app.inner.runtime.block_on(async {
        let library = crate::Library::create(
            info,
            device,
            app.device().identity.key(),
            "Other",
            crate::devices::sync::new_discovery_secret(),
            app.inner.services.library_storage.clone(),
            store.files.clone(),
        )
        .await
        .unwrap();
        library
            .catalog
            .register_tracks(blobs.iter().map(|blob| plain_track(*blob)).collect())
            .await
            .unwrap();
        library
    });
    Some(library)
}

fn present() -> tape_storage::Status {
    tape_storage::Status::Present
}

#[test]
fn leaving_deletes_the_files_only_this_library_used_and_its_database() {
    let dir = tempfile::tempdir().unwrap();
    let app = open_with_storage(dir.path());
    let view = app_with_library(&app);
    let library = open_library(&app);
    let db_path = library.info.db_path.clone();
    let audio = put(&app, 1, present(), false);
    let cover = put(&app, 2, present(), true);
    let lost = put(&app, 3, tape_storage::Status::Missing, false);
    app.inner
        .runtime
        .block_on(
            library
                .catalog
                .register_tracks(vec![tape_core::ops::NewTrack {
                    cover: Some(tape_core::ops::Cover {
                        blob: blob_text(2),
                        size: 1,
                    }),
                    ..plain_track(1)
                }]),
        )
        .unwrap();
    drop(library);

    leave(&app, &view);
    assert!(!audio.exists() && !cover.exists() && !lost.exists());
    assert!(!has_row(&app, 1) && !has_row(&app, 2) && !has_row(&app, 3));
    assert!(!db_path.exists());
}

#[test]
fn a_file_another_recorded_library_uses_stays() {
    let dir = tempfile::tempdir().unwrap();
    let app = open_with_storage(dir.path());
    let view = app_with_library(&app);
    let shared = put(&app, 1, present(), false);
    let only_here = put(&app, 5, present(), false);
    let other = record_other_library(&app, &[1], None).unwrap();

    leave(&app, &view);
    assert!(shared.exists() && has_row(&app, 1));
    assert!(!only_here.exists() && !has_row(&app, 5));
    drop(other);
}

#[test]
fn nothing_is_deleted_when_a_recorded_library_cannot_be_read() {
    let dir = tempfile::tempdir().unwrap();
    let app = open_with_storage(dir.path());
    let view = app_with_library(&app);
    let file = put(&app, 1, present(), false);
    let _other = record_other_library(&app, &[], Some(b"not a database"));

    leave(&app, &view);
    assert_eq!(app.mode(), TapeMode::Onboarding);
    assert!(file.exists() && has_row(&app, 1));
}

#[test]
fn a_file_outside_the_apps_folders_is_never_deleted() {
    let dir = tempfile::tempdir().unwrap();
    let app = open_with_storage(dir.path());
    let view = app_with_library(&app);
    let elsewhere = tempfile::tempdir().unwrap();
    let theirs = elsewhere.path().join("song.flac");
    std::fs::write(&theirs, b"mine").unwrap();
    let row = tape_storage::StoredFile {
        blob: tape_core::ops::BlobId([7; 32]),
        path: theirs.clone(),
        status: present(),
        size: 4,
        image: None,
    };
    app.inner
        .runtime
        .block_on(app.device().store.files.record(&[row]))
        .unwrap();

    leave(&app, &view);
    assert!(theirs.exists() && has_row(&app, 7));
}

#[test]
fn the_imported_sources_stay_and_importing_again_brings_the_files_back() {
    let dir = tempfile::tempdir().unwrap();
    let music = music(dir.path(), SIMPLE);
    let app = open_with_storage(&dir.path().join("app"));
    let view = app_with_library(&app);
    import(&view, &music, |import| import.imported == 2);
    let rows = |app: &TapeApp| {
        app.inner
            .runtime
            .block_on(app.device().store.files.with_status(present()))
            .unwrap()
    };
    let copies: Vec<PathBuf> = rows(&app).into_iter().map(|file| file.path).collect();
    assert_eq!(copies.len(), 2);

    leave(&app, &view);
    assert!(copies.iter().all(|copy| !copy.exists()));
    assert!(rows(&app).is_empty());
    assert!(music.join("sine.flac").exists() && music.join("sine.mp3").exists());

    // A new library: the remembered sources are stale and import again.
    let view = app_with_library(&app);
    import(&view, &music, |import| import.imported == 2);
    assert_eq!(rows(&app).len(), 2);
    assert!(rows(&app).iter().all(|file| file.path.exists()));
    view.commands
        .dispatch(crate::AppCommand::Catalog(
            crate::CatalogCommand::RefreshLibrary,
        ))
        .unwrap();
    let catalog = wait_for(view.views.catalog.updates.clone(), |catalog| {
        track_rows(catalog).len() == 2
    });
    let source = library_tracks(&app);
    for row in track_rows(&catalog) {
        assert!(
            app.inner
                .runtime
                .block_on(source.item(track_id(&row.id)))
                .is_some()
        );
    }
}

/// Library storage that also makes a thumbnail for each cover.
struct ThumbnailedStorage(TempLibraryStorage);

impl LibraryStorageService for ThumbnailedStorage {
    fn artwork_thumbnail_specs(&self) -> Vec<ArtworkThumbnailSpec> {
        vec![ArtworkThumbnailSpec {
            edge_px: 64,
            format: crate::ArtworkImageFormat::Jpeg,
        }]
    }

    fn audio_path(&self, blob_id: &BlobId, extension: Option<&str>) -> PathBuf {
        self.0.audio_path(blob_id, extension)
    }

    fn artwork_original_path(&self, blob_id: &BlobId, extension: Option<&str>) -> PathBuf {
        self.0.artwork_original_path(blob_id, extension)
    }

    fn artwork_thumbnail_path(&self, blob_id: &BlobId, spec: ArtworkThumbnailSpec) -> PathBuf {
        self.0.artwork_thumbnail_path(blob_id, spec)
    }
}

/// Library storage with a small and a large thumbnail, each in its folder.
struct TwoThumbnails(PathBuf);

impl LibraryStorageService for TwoThumbnails {
    fn artwork_thumbnail_specs(&self) -> Vec<ArtworkThumbnailSpec> {
        [64, 256]
            .map(|edge_px| ArtworkThumbnailSpec {
                edge_px,
                format: crate::ArtworkImageFormat::Jpeg,
            })
            .to_vec()
    }

    fn audio_path(&self, _: &BlobId, _: Option<&str>) -> PathBuf {
        self.0.join("audio")
    }

    fn artwork_original_path(&self, _: &BlobId, _: Option<&str>) -> PathBuf {
        self.0.join("original")
    }

    fn artwork_thumbnail_path(&self, _: &BlobId, spec: ArtworkThumbnailSpec) -> PathBuf {
        self.0.join(spec.edge_px.to_string())
    }
}

/// A cover seen while its thumbnails are written (the small one done, not
/// the large one) is shown with the large one once it is there too, not with
/// the small one alone for the rest of the session.
#[test]
fn a_view_finds_the_right_thumbnail_once_it_is_written() {
    let dir = tempfile::tempdir().unwrap();
    let app = open_with_storage(dir.path());
    let _view = app_with_library(&app);
    let active = open_library(&app);
    let storage = TwoThumbnails(dir.path().join("thumbs"));
    std::fs::create_dir_all(&storage.0).unwrap();
    let small = storage.0.join("64");
    let large = storage.0.join("256");
    let library = crate::Library::new(active.info, active.catalog, Arc::new(storage), active.files);
    let blob = blob_text(1);
    // The original's row says present but its file is gone: it is not given.
    app.inner
        .runtime
        .block_on(library.files.record(&[tape_storage::StoredFile {
            blob,
            path: dir.path().join("gone.jpg"),
            status: present(),
            size: 1,
            image: Some(tape_storage::ImageSize {
                width: 300,
                height: 300,
            }),
        }]))
        .unwrap();

    let thumbnails = |library: &crate::Library| {
        let local = app
            .inner
            .runtime
            .block_on(library.local_files([&blob]))
            .unwrap();
        library
            .artwork_lookup()
            .get(Some(&blob), &local)
            .map(|artwork| artwork.thumbnails)
    };
    assert_eq!(thumbnails(&library), None);
    std::fs::write(&small, b"t").unwrap();
    crate::store::library::invalidate_thumbnail(blob);
    assert_eq!(thumbnails(&library), Some(vec![(64, small.clone())]));
    let mut image = std::io::Cursor::new(Vec::new());
    image::DynamicImage::new_rgb8(300, 300)
        .write_to(&mut image, image::ImageFormat::Png)
        .unwrap();
    app.inner
        .runtime
        .block_on(crate::store::library::write_artwork_thumbnails(
            &*library.storage,
            &blob,
            image.get_ref(),
        ))
        .unwrap();
    assert!(large.is_file());
    let both = Some(vec![(64, small), (256, large.clone())]);
    assert_eq!(thumbnails(&library), both);
    // They are kept: found again without a look at the disk.
    std::fs::remove_file(&large).unwrap();
    assert_eq!(thumbnails(&library), both);
}

#[test]
fn the_cleanup_deletes_thumbnails_and_leaves_downloads_alone() {
    let dir = tempfile::tempdir().unwrap();
    let app = open_with_storage(dir.path());
    let paths = ThumbnailedStorage(TempLibraryStorage {
        root: dir.path().join("files"),
    });
    let cover = put(&app, 2, present(), true);
    let thumbnail = paths.artwork_thumbnail_path(&blob_text(2), paths.artwork_thumbnail_specs()[0]);
    std::fs::create_dir_all(thumbnail.parent().unwrap()).unwrap();
    std::fs::write(&thumbnail, b"t").unwrap();
    // Left by an app stopped while it wrote the thumbnail.
    let half_written = crate::store::library::partial_thumbnail_path(&thumbnail);
    std::fs::write(&half_written, b"t").unwrap();
    let partial = put(&app, 4, tape_storage::Status::Downloading, false);

    let cleanup = app
        .inner
        .runtime
        .block_on(crate::files::cleanup::delete_unreferenced(
            &app.device().store,
            &app.device().store.files,
            &paths,
        ));
    assert_eq!(cleanup.deleted, 1);
    assert_eq!(cleanup.failed, 0);
    assert!(cleanup.refused.is_none());
    assert!(!cover.exists() && !thumbnail.exists() && !has_row(&app, 2));
    assert!(!half_written.exists());
    assert!(partial.exists() && has_row(&app, 4));
}

// Deleting the file of a track (ADR 0001, `ReleasedFiles`).

/// A track on `blob` whose file is here and reported, with a cover file if
/// `cover` is a blob. Returns the audio file's path.
fn local_track(app: &TapeApp, view: &AppCommandView, blob: u8, cover: Option<u8>) -> PathBuf {
    let path = put(app, blob, present(), false);
    if let Some(cover) = cover {
        put(app, cover, present(), true);
    }
    let library = open_library(app);
    app.inner.runtime.block_on(async {
        library
            .catalog
            .register_tracks(vec![tape_core::ops::NewTrack {
                cover: cover.map(|cover| tape_core::ops::Cover {
                    blob: blob_text(cover),
                    size: 1,
                }),
                ..plain_track(blob)
            }])
            .await
            .unwrap();
        library
            .catalog
            .record_arrivals(Vec::new(), vec![blob_text(blob)])
            .await
            .unwrap();
    });
    view.commands
        .dispatch(crate::AppCommand::Catalog(
            crate::CatalogCommand::RefreshLibrary,
        ))
        .unwrap();
    wait_for(view.views.catalog.updates.clone(), |catalog| {
        let rows = track_rows(catalog);
        rows.len() == 1 && matches!(rows[0].file, crate::FileStatus::Local(_))
    });
    path
}

fn delete_file(view: &AppCommandView, row: &crate::TrackRowViewModel) {
    view.commands
        .dispatch(crate::AppCommand::Files(crate::FileCommand::DeleteFiles(
            crate::DownloadScope::Track(row.id.clone()),
        )))
        .unwrap();
}

#[test]
fn deleting_a_file_keeps_the_track_and_the_cover() {
    let dir = tempfile::tempdir().unwrap();
    let app = open_with_storage(dir.path());
    let view = app_with_library(&app);
    let audio = local_track(&app, &view, 1, Some(2));
    let cover = app.device().store.files.clone();
    let cover = app
        .inner
        .runtime
        .block_on(cover.get(tape_core::ops::BlobId([2; 32])))
        .unwrap()
        .unwrap()
        .path;
    let own = open_library(&app).catalog.device_id();
    assert_eq!(holders(&app, &blob_text(1)), [own]);

    delete_file(&view, &rows(&view)[0]);
    wait_for(view.views.catalog.updates.clone(), |catalog| {
        let rows = track_rows(catalog);
        rows.len() == 1 && rows[0].file == crate::FileStatus::Remote
    });
    assert!(!audio.exists() && !has_row(&app, 1));
    assert!(cover.exists() && has_row(&app, 2));
    assert!(holders(&app, &blob_text(1)).is_empty());

    // The track is still in the library, but is not on this device any more.
    view.commands
        .dispatch(crate::AppCommand::Catalog(
            crate::CatalogCommand::SetLocalOnly(true),
        ))
        .unwrap();
    wait_for(view.views.catalog.updates.clone(), |catalog| {
        track_rows(catalog).is_empty()
    });
    view.commands
        .dispatch(crate::AppCommand::Catalog(
            crate::CatalogCommand::SetLocalOnly(false),
        ))
        .unwrap();
    wait_for(view.views.catalog.updates.clone(), |catalog| {
        track_rows(catalog).len() == 1
    });
}

#[test]
fn a_deleted_file_is_unreported_and_downloading_it_again_reports_it() {
    let laptop_dir = tempfile::tempdir().unwrap();
    let album = music(laptop_dir.path(), SIMPLE);
    let phone_dir = tempfile::tempdir().unwrap();
    let laptop = open_networked(laptop_dir.path(), "Laptop");
    let phone = open_networked(phone_dir.path(), "Phone");
    let (laptop_view, phone_view) = create_and_join(&laptop, &phone);
    import(&laptop_view, &album, |import| import.imported == 2);
    let phone_id = open_library(&phone).catalog.device_id();
    until_reported("the laptop on the phone's rows", &phone_view, |rows| {
        rows.len() == 2 && rows.iter().all(|row| !row.reported_on.is_empty())
    });
    phone_view
        .commands
        .dispatch(crate::AppCommand::Files(crate::FileCommand::Download(
            crate::DownloadScope::Library,
        )))
        .unwrap();
    until_reported("the phone on the laptop's rows", &laptop_view, |rows| {
        rows.len() == 2 && rows.iter().all(|row| reported_by(&laptop, row, phone_id))
    });
    until_reported("the downloads", &phone_view, |rows| {
        rows.len() == 2
            && rows
                .iter()
                .all(|row| matches!(row.file, crate::FileStatus::Local(_)))
    });

    let target = rows(&phone_view)[0].clone();
    let Some(path) = (match &target.file {
        crate::FileStatus::Local(path) => Some(path.clone()),
        _ => None,
    }) else {
        unreachable!()
    };
    delete_file(&phone_view, &target);
    until_reported("the deleted file on the phone", &phone_view, |rows| {
        rows.iter()
            .any(|row| row.id == target.id && row.file == crate::FileStatus::Remote)
    });
    assert!(!path.exists());
    // The laptop no longer lists the phone for that track only.
    until_reported("the release on the laptop", &laptop_view, |rows| {
        rows.len() == 2
            && rows
                .iter()
                .all(|row| reported_by(&laptop, row, phone_id) == (row.id != target.id))
    });

    phone_view
        .commands
        .dispatch(crate::AppCommand::Files(crate::FileCommand::Download(
            crate::DownloadScope::Track(target.id.clone()),
        )))
        .unwrap();
    until_reported("the file back on the phone", &phone_view, |rows| {
        rows.iter()
            .any(|row| row.id == target.id && matches!(row.file, crate::FileStatus::Local(_)))
    });
    until_reported("the report on the laptop", &laptop_view, |rows| {
        rows.len() == 2 && rows.iter().all(|row| reported_by(&laptop, row, phone_id))
    });
}

/// Whether `device` reported having the file of `row`, as `app`'s catalog
/// knows. Not from the row: a row of a file on this device names no one.
fn reported_by(
    app: &TapeApp,
    row: &crate::TrackRowViewModel,
    device: tape_core::ops::DeviceId,
) -> bool {
    row.blob
        .as_ref()
        .is_some_and(|blob| holders(app, blob).contains(&device))
}

#[test]
fn the_file_of_the_track_playing_is_not_deleted() {
    let dir = tempfile::tempdir().unwrap();
    let (_app, view, players) = app_with_players(dir.path());
    let all = rows(&view);
    let op = |row: &crate::TrackRowViewModel| tape_core::ops::TrackId::try_from(&row.id).unwrap();
    play(&view, &all[0]);
    until("the player", || players.made() == 1);
    let sim = players.handle(0);
    until("the first track", || sim.current() == Some(op(&all[0])));

    delete_file(&view, &all[0]);
    until("the refusal", || {
        last_error(&view).is_some_and(|error| error.contains("playing"))
    });
    let crate::FileStatus::Local(path) = &all[0].file else {
        panic!("an imported track is local");
    };
    assert!(path.exists());
    assert!(matches!(rows(&view)[0].file, crate::FileStatus::Local(_)));
}

#[test]
fn a_file_another_recorded_library_uses_is_not_deleted() {
    let dir = tempfile::tempdir().unwrap();
    let app = open_with_storage(dir.path());
    let view = app_with_library(&app);
    let file = local_track(&app, &view, 1, None);
    let other = record_other_library(&app, &[1], None).unwrap();

    delete_file(&view, &rows(&view)[0]);
    until("the refusal", || {
        last_error(&view).is_some_and(|error| error.contains("Another library"))
    });
    assert_untouched(&app, &view, &file);
    drop(other);
}

#[test]
fn a_file_is_not_deleted_when_a_recorded_library_cannot_be_read() {
    let dir = tempfile::tempdir().unwrap();
    let app = open_with_storage(dir.path());
    let view = app_with_library(&app);
    let file = local_track(&app, &view, 1, None);
    let _other = record_other_library(&app, &[], Some(b"not a database"));

    delete_file(&view, &rows(&view)[0]);
    until("the refusal", || {
        last_error(&view).is_some_and(|error| error.contains("Cannot check"))
    });
    assert_untouched(&app, &view, &file);
}

/// A library made by another version of the app cannot be opened at all:
/// a deletion the user asks for does not check it, and warns.
#[test]
fn a_library_of_another_version_is_not_checked_and_a_warning_says_so() {
    let dir = tempfile::tempdir().unwrap();
    let app = open_with_storage(dir.path());
    let view = app_with_library(&app);
    let file = local_track(&app, &view, 1, None);
    let other = record_other_library(&app, &[1], None).unwrap();
    let path = other.catalog.db_path().to_path_buf();
    drop(other);
    app.inner.runtime.block_on(async {
        let db = turso::Builder::new_local(path.to_str().unwrap())
            .experimental_materialized_views(true)
            .experimental_index_method(true)
            .build()
            .await
            .unwrap();
        db.connect()
            .unwrap()
            .execute(
                "UPDATE schema_meta SET value = ?1 WHERE key = 'catalog_schema_version'",
                [(tape_catalog::schema::CATALOG_SCHEMA_VERSION + 1).to_string()],
            )
            .await
            .unwrap();
    });

    delete_file(&view, &rows(&view)[0]);
    until("the file deleted", || !file.exists());
    assert_eq!(last_error(&view), None);
    let notice = wait_for(view.views.status.updates.clone(), |status| {
        status.notice.is_some()
    })
    .notice
    .unwrap();
    assert!(notice.warning);
    assert!(notice.text.contains("“Other”"), "{}", notice.text);
}

/// A record whose catalog was never written (an interrupted join) uses no
/// file: it must not block deleting forever.
#[test]
fn a_recorded_library_without_a_catalog_does_not_block_deleting() {
    let dir = tempfile::tempdir().unwrap();
    let app = open_with_storage(dir.path());
    let view = app_with_library(&app);
    let file = local_track(&app, &view, 1, None);
    let other = record_other_library(&app, &[], None).unwrap();
    let path = app
        .inner
        .runtime
        .block_on(app.device().store.libraries())
        .unwrap()
        .into_iter()
        .find(|library| library.name == "Other")
        .unwrap()
        .db_path;
    drop(other);
    std::fs::remove_dir_all(path.parent().unwrap()).unwrap();

    delete_file(&view, &rows(&view)[0]);
    until("the file deleted", || !file.exists());
    assert_eq!(last_error(&view), None);
}

#[test]
fn a_file_outside_the_apps_folders_is_not_deleted_by_the_user_either() {
    let dir = tempfile::tempdir().unwrap();
    let app = open_with_storage(dir.path());
    let view = app_with_library(&app);
    let elsewhere = tempfile::tempdir().unwrap();
    let theirs = elsewhere.path().join("song.flac");
    std::fs::write(&theirs, b"mine").unwrap();
    app.inner
        .runtime
        .block_on(app.device().store.files.record(&[tape_storage::StoredFile {
            blob: tape_core::ops::BlobId([1; 32]),
            path: theirs.clone(),
            status: present(),
            size: 4,
            image: None,
        }]))
        .unwrap();
    let library = open_library(&app);
    app.inner.runtime.block_on(async {
        library
            .catalog
            .register_tracks(vec![plain_track(1)])
            .await
            .unwrap();
        library
            .catalog
            .record_arrivals(Vec::new(), vec![blob_text(1)])
            .await
            .unwrap();
    });
    view.commands
        .dispatch(crate::AppCommand::Catalog(
            crate::CatalogCommand::RefreshLibrary,
        ))
        .unwrap();
    wait_for(view.views.catalog.updates.clone(), |catalog| {
        track_rows(catalog).len() == 1
    });

    delete_file(&view, &rows(&view)[0]);
    until("the refusal", || {
        last_error(&view).is_some_and(|error| error.contains("app's folders"))
    });
    assert_untouched(&app, &view, &theirs);
}

/// After a refusal: the file, its row and its report are as they were.
fn assert_untouched(app: &TapeApp, view: &AppCommandView, file: &Path) {
    let own = open_library(app).catalog.device_id();
    assert!(file.exists() && has_row(app, 1));
    assert_eq!(holders(app, &blob_text(1)), [own]);
    assert!(matches!(rows(view)[0].file, crate::FileStatus::Local(_)));
}

#[test]
fn the_next_track_deleted_is_not_played() {
    let dir = tempfile::tempdir().unwrap();
    let (_app, view, players) = app_with_players(dir.path());
    let all = rows(&view);
    let op = |row: &crate::TrackRowViewModel| tape_core::ops::TrackId::try_from(&row.id).unwrap();
    play(&view, &all[0]);
    until("the player", || players.made() == 1);
    let sim = players.handle(0);
    until("the first track", || sim.current() == Some(op(&all[0])));
    // The next one is already in the window the player was given.
    until("the next track in the window", || {
        sim.windows()
            .last()
            .is_some_and(|(tracks, _)| tracks.contains(&op(&all[1])))
    });

    delete_file(&view, &all[1]);
    until("the file to be gone", || {
        rows(&view)[1].file == crate::FileStatus::Remote
    });
    // The window was given again without it.
    until("the window without it", || {
        sim.windows()
            .last()
            .is_some_and(|(tracks, _)| !tracks.contains(&op(&all[1])))
    });

    // Skipping goes on to the next one that is here.
    view.commands
        .dispatch(crate::AppCommand::Playback(crate::PlaybackCommand::Skip))
        .unwrap();
    until("the track after", || sim.current() == Some(op(&all[2])));
    // And it never played the deleted one, to the end of the list.
    sim.advance(60_000);
    view.commands
        .dispatch(crate::AppCommand::Playback(crate::PlaybackCommand::Skip))
        .unwrap();
    std::thread::sleep(Duration::from_millis(300));
    assert_ne!(sim.current(), Some(op(&all[1])));
    assert!(
        sim.windows()
            .last()
            .is_some_and(|(tracks, _)| !tracks.contains(&op(&all[1])))
    );
}

// Deleting the files of every track (`DeleteFiles(Library)`).

fn delete_all_files(view: &AppCommandView) {
    view.commands
        .dispatch(crate::AppCommand::Files(crate::FileCommand::DeleteFiles(
            crate::DownloadScope::Library,
        )))
        .unwrap();
}

/// Waits for the outcome of `DeleteFiles` of more than a track, and
/// returns it.
fn deletion_message(view: &AppCommandView) -> String {
    wait_for(view.views.downloads.updates.clone(), |downloads| {
        downloads
            .message
            .as_ref()
            .is_some_and(|message| !message.starts_with("Deleting"))
    })
    .message
    .unwrap()
}

fn local_path(row: &crate::TrackRowViewModel) -> PathBuf {
    match &row.file {
        crate::FileStatus::Local(path) => path.clone(),
        other => panic!("{} is not here: {other:?}", row.title),
    }
}

#[test]
fn deleting_every_file_keeps_the_one_playing_and_they_can_be_downloaded_again() {
    let laptop_dir = tempfile::tempdir().unwrap();
    let album = music(laptop_dir.path(), SIMPLE);
    let phone_dir = tempfile::tempdir().unwrap();
    let laptop = open_networked(laptop_dir.path(), "Laptop");
    let players = Arc::new(SimPlayers::default());
    let phone = open_networked_app(
        phone_dir.path(),
        "Phone",
        None,
        TapeAppServices {
            player: players.clone(),
            ..storage_services(phone_dir.path(), Some(Arc::default()))
        },
    );
    let (laptop_view, phone_view) = create_and_join(&laptop, &phone);
    import(&laptop_view, &album, |import| import.imported == 2);
    let phone_id = open_library(&phone).catalog.device_id();
    until_reported("the laptop on the phone's rows", &phone_view, |rows| {
        rows.len() == 2 && rows.iter().all(|row| !row.reported_on.is_empty())
    });
    phone_view
        .commands
        .dispatch(crate::AppCommand::Files(crate::FileCommand::Download(
            crate::DownloadScope::Library,
        )))
        .unwrap();
    until_reported("the downloads", &phone_view, |rows| {
        rows.len() == 2
            && rows
                .iter()
                .all(|row| matches!(row.file, crate::FileStatus::Local(_)))
    });
    let downloaded: Vec<PathBuf> = rows(&phone_view).iter().map(local_path).collect();
    let originals: Vec<PathBuf> = rows(&laptop_view).iter().map(local_path).collect();
    let playing = rows(&phone_view)[0].clone();
    play(&phone_view, &playing);
    until("the player", || players.made() == 1);
    let sim = players.handle(0);
    until("the track playing", || sim.current().is_some());
    // Only the idle track's file will be removed. The laptop has it.
    let plan = || {
        phone
            .inner
            .runtime
            .block_on(phone.plan_removal(crate::DownloadScope::Library))
            .unwrap()
    };
    // The download marks set the tracks on this device within a second.
    until("the tracks on the phone", || plan().local_tracks == 2);
    let plan = plan();
    assert_eq!((plan.tracks, plan.last_copies), (1, 0));
    assert_eq!(plan.playing, Some(playing.id.clone()));

    delete_all_files(&phone_view);
    let message = deletion_message(&phone_view);
    assert!(
        message.starts_with("Deleted 1 downloaded files") && message.ends_with("Kept 1: playing."),
        "{message}"
    );
    assert_eq!(last_error(&phone_view), None);
    assert!(downloaded[0].exists() && !downloaded[1].exists());
    assert!(originals.iter().all(|path| path.exists()));
    // The track playing plays on.
    assert!(sim.current().is_some());
    // The tracks stay; the one deleted is on the laptop only.
    until_reported("the release on the phone", &phone_view, |rows| {
        rows.len() == 2
            && matches!(rows[0].file, crate::FileStatus::Local(_))
            && rows[1].file == crate::FileStatus::Remote
    });
    until_reported("the release on the laptop", &laptop_view, |rows| {
        rows.len() == 2
            && rows
                .iter()
                .all(|row| reported_by(&laptop, row, phone_id) == (row.id == playing.id))
    });

    phone_view
        .commands
        .dispatch(crate::AppCommand::Files(crate::FileCommand::Download(
            crate::DownloadScope::Library,
        )))
        .unwrap();
    until_reported("the files back on the phone", &phone_view, |rows| {
        rows.len() == 2
            && rows
                .iter()
                .all(|row| matches!(row.file, crate::FileStatus::Local(_)))
    });
}

#[test]
fn deleting_every_file_keeps_shared_and_external_files_but_ignores_peer_reports() {
    let dir = tempfile::tempdir().unwrap();
    let app = open_with_storage(dir.path());
    let view = app_with_library(&app);
    // 1: no other device has it; 2: another library uses it; 3: the user's.
    let only = put(&app, 1, present(), false);
    let shared = put(&app, 2, present(), false);
    let elsewhere = tempfile::tempdir().unwrap();
    let theirs = elsewhere.path().join("song.flac");
    std::fs::write(&theirs, b"mine").unwrap();
    let files = app.device().store.files.clone();
    app.inner
        .runtime
        .block_on(files.record(&[tape_storage::StoredFile {
            blob: tape_core::ops::BlobId([3; 32]),
            path: theirs.clone(),
            status: present(),
            size: 4,
            image: None,
        }]))
        .unwrap();
    let library = open_library(&app);
    app.inner.runtime.block_on(async {
        let catalog = &library.catalog;
        catalog
            .register_tracks((1u8..=3).map(plain_track).collect())
            .await
            .unwrap();
        catalog
            .record_arrivals(Vec::new(), (1u8..=3).map(blob_text).collect())
            .await
            .unwrap();
    });
    let other = record_other_library(&app, &[2], None).unwrap();

    let plan = app
        .inner
        .runtime
        .block_on(app.plan_removal(crate::DownloadScope::Library))
        .unwrap();
    assert_eq!((plan.tracks, plan.last_copies), (3, 3));

    delete_all_files(&view);
    assert_eq!(
        deletion_message(&view),
        "Deleted 1 downloaded files (0.0 MB). Kept 1: another library on this device uses. \
         Kept 1: outside the app's folders."
    );
    assert_eq!(last_error(&view), None);
    let own = library.catalog.device_id();
    assert!(!only.exists() && !has_row(&app, 1));
    assert!(holders(&app, &blob_text(1)).is_empty());
    for (blob, path) in [(2, &shared), (3, &theirs)] {
        assert!(path.exists() && has_row(&app, blob));
        assert_eq!(holders(&app, &blob_text(blob)), [own]);
    }
    drop(other);
}

// Deleting tracks from the library (`DeleteTracks`).

#[test]
fn deleting_tracks_deletes_only_the_files_nothing_else_uses() {
    let dir = tempfile::tempdir().unwrap();
    let app = open_with_storage(dir.path());
    let view = app_with_library(&app);
    // 1: only its track; 2: also a track that stays; 3: another library's.
    let paths: Vec<PathBuf> = (1u8..=3)
        .map(|blob| put(&app, blob, present(), false))
        .collect();
    let library = open_library(&app);
    let copy = tape_core::ops::NewTrack {
        title: "Copy".to_owned(),
        ..plain_track(2)
    };
    app.inner.runtime.block_on(async {
        let catalog = &library.catalog;
        let mut tracks: Vec<_> = (1u8..=3).map(plain_track).collect();
        tracks.push(copy);
        catalog.register_tracks(tracks).await.unwrap();
        catalog
            .record_arrivals(Vec::new(), (1u8..=3).map(blob_text).collect())
            .await
            .unwrap();
    });
    let other = record_other_library(&app, &[3], None).unwrap();
    view.commands
        .dispatch(crate::AppCommand::Catalog(
            crate::CatalogCommand::RefreshLibrary,
        ))
        .unwrap();
    let all = wait_for(view.views.catalog.updates.clone(), |catalog| {
        track_rows(catalog).len() == 4
    });
    let deleted: Vec<_> = track_rows(&all)
        .into_iter()
        .filter(|row| row.title != "Copy")
        .map(|row| row.id)
        .collect();

    view.commands
        .dispatch(crate::AppCommand::Catalog(
            crate::CatalogCommand::DeleteTracks(crate::DownloadScope::Tracks(deleted)),
        ))
        .unwrap();
    let left = wait_for(view.views.catalog.updates.clone(), |catalog| {
        track_rows(catalog).len() == 1
    });
    assert_eq!(track_rows(&left)[0].title, "Copy");
    until("the unused file to be deleted", || !paths[0].exists());
    assert!(!has_row(&app, 1));
    assert_eq!(last_error(&view), None);
    for blob in [2u8, 3] {
        assert!(paths[usize::from(blob) - 1].exists() && has_row(&app, blob));
    }
    drop(other);
}

#[test]
fn an_artist_and_album_share_the_desktop_stack_beside_the_listing() {
    use crate::{CatalogCommand::*, CatalogViewModel, Route, StackId};

    let dir = tempfile::tempdir().unwrap();
    let app = open_with_storage(dir.path());
    let view = app_with_library(&app);
    let (a, b) = two_albums(&app, &view);
    let detail = view.views.detail.updates.clone();
    let send = |command| catalog_command(&view, command);

    assert!(view.views.detail.view.is_none());
    send(full_library(GroupBy::Artist, false));
    let listing = wait_for(
        view.views.catalog.updates.clone(),
        |view| matches!(view, CatalogViewModel::Artists(artists) if !artists.window.rows.is_empty() && !artists.window.metadata.rail.ticks.is_empty()),
    );
    let CatalogViewModel::Artists(artists) = &listing else {
        unreachable!()
    };
    let artist = crate::Page::Artist(artists.window.rows[0].id.clone());
    let push = |route: Route| {
        push_page(&view, route);
    };
    push(Route::Artist(artists.window.rows[0].id.clone()));
    let opened = wait_for(detail.clone(), |detail| {
        detail
            .as_ref()
            .is_some_and(|detail| detail.item.page() == artist)
    });
    assert_eq!(opened.unwrap().item.tracks().count(), 3);
    assert_eq!(*view.views.catalog.updates.borrow(), listing);

    for route in [
        Route::Album(b.clone()),
        Route::Artist(artists.window.rows[0].id.clone()),
        Route::Album(a.clone()),
    ] {
        push(route.clone());
        wait_for(detail.clone(), |detail| {
            detail
                .as_ref()
                .is_some_and(|detail| match (&detail.item.page(), &route) {
                    (crate::Page::Album(id), Route::Album(want)) => id == want,
                    (crate::Page::Artist(id), Route::Artist(want)) => id == want,
                    _ => false,
                })
        });
        assert_eq!(*view.views.catalog.updates.borrow(), listing);
    }

    // The rail changes the listing under the pages and leaves them.
    send(full_library(GroupBy::Album, false));
    wait_for(view.views.catalog.updates.clone(), |view| {
        matches!(view, CatalogViewModel::Albums(_))
    });
    assert_eq!(
        detail.borrow().as_ref().unwrap().item.page(),
        crate::Page::Album(a.clone())
    );
    let navigation = view.views.navigation.updates.clone();
    assert_eq!(navigation.borrow().stack(StackId::Desktop).len(), 4);
    send(CloseAll(StackId::Desktop));
    wait_for(detail.clone(), Option::is_none);
    assert!(navigation.borrow().stack(StackId::Desktop).is_empty());
}

#[test]
fn the_detail_refreshes_after_album_edits_and_is_removed_when_the_album_is_deleted() {
    use crate::{CatalogCommand::*, CatalogViewModel};

    let dir = tempfile::tempdir().unwrap();
    let app = open_with_storage(dir.path());
    let view = app_with_library(&app);
    let (a, _) = two_albums(&app, &view);
    catalog_command(&view, full_library(GroupBy::Album, false));
    let opened = crate::DetailViewModel::Album(open_album(&view, &a));
    let panel = view.views.detail.updates.clone();
    let track = opened.tracks().next().unwrap();
    let result = app
        .inner
        .runtime
        .block_on(app.edit_tracks(vec![crate::TrackEdit {
            track: track.id.clone(),
            field: crate::TrackField::Title,
            before: crate::TrackValue::Title(track.title.clone()),
            after: crate::TrackValue::Title("Edited title".into()),
        }]))
        .unwrap();
    assert_eq!(result.written, 1);
    wait_for(panel.clone(), |panel| {
        panel.as_ref().is_some_and(|panel| {
            panel
                .item
                .tracks()
                .any(|track| track.title == "Edited title")
        })
    });
    catalog_command(
        &view,
        DeleteTracks(crate::DownloadScope::Albums(vec![a.clone()])),
    );
    wait_for(panel, Option::is_none);
    wait_for(view.views.navigation.updates.clone(), |navigation| {
        navigation.top().is_none()
    });
    wait_for(view.views.catalog.updates, |view| {
        matches!(view, CatalogViewModel::Albums(view)
            if view.window.rows.len() == 1)
    });
}

#[test]
fn the_top_album_follows_a_rename_keeping_its_entry() {
    use crate::DetailViewModel;

    let dir = tempfile::tempdir().unwrap();
    let app = open_with_storage(dir.path());
    let view = app_with_library(&app);
    let (old, _) = two_albums(&app, &view);
    let panel = view.views.detail.updates.clone();
    let opened = DetailViewModel::Album(open_album(&view, &old));
    let entry = top_entry(&view);
    let edits = opened
        .tracks()
        .map(|track| move_album_track(track, "Renamed"))
        .collect();
    let result = app.inner.runtime.block_on(app.edit_tracks(edits)).unwrap();
    assert_eq!(result.written, 2);

    let renamed = wait_for(panel, |panel| {
        let panel = panel.as_ref().expect("the detail went during the rename");
        matches!(&panel.item, DetailViewModel::Album(album) if album.name == "Renamed")
    })
    .unwrap();
    assert_eq!(renamed.entry, entry);
    let renamed = renamed.item;
    assert!(
        renamed
            .tracks()
            .map(|track| &track.id)
            .eq(opened.tracks().map(|track| &track.id))
    );
    assert_ne!(renamed.page(), crate::Page::Album(old));
    let navigation = view.views.navigation.updates.clone();
    let followed = wait_for(navigation, |navigation| {
        navigation.top().is_some_and(|top| top.title == "Renamed")
    });
    let top = followed.top().unwrap();
    assert_eq!(top.id, entry);
    assert_eq!(
        top.route,
        match renamed.page() {
            crate::Page::Album(id) => crate::Route::Album(id),
            crate::Page::Artist(_) => unreachable!(),
        }
    );
}

#[test]
fn the_top_album_is_removed_when_its_tracks_split_between_albums() {
    let dir = tempfile::tempdir().unwrap();
    let app = open_with_storage(dir.path());
    let view = app_with_library(&app);
    let (old, _) = two_albums(&app, &view);
    let panel = view.views.detail.updates.clone();
    let opened = crate::DetailViewModel::Album(open_album(&view, &old));
    let edits = opened
        .tracks()
        .zip(["B", "C"])
        .map(|(track, album)| move_album_track(track, album))
        .collect();
    let result = app.inner.runtime.block_on(app.edit_tracks(edits)).unwrap();
    assert_eq!(result.written, 2);

    wait_for(panel, Option::is_none);
    wait_for(view.views.navigation.updates.clone(), |navigation| {
        navigation.top().is_none()
    });
}

#[test]
fn the_detail_is_the_top_of_the_stack_and_a_gone_top_shows_the_entry_under_it() {
    use crate::CatalogCommand::*;
    use crate::{Route, StackId};

    let dir = tempfile::tempdir().unwrap();
    let app = open_with_storage(dir.path());
    let view = app_with_library(&app);
    let (a, b) = two_albums(&app, &view);
    let detail = view.views.detail.updates.clone();
    let shows = |album: tape_core::AlbumId| {
        move |detail: &Option<crate::Detail>| {
            detail
                .as_ref()
                .is_some_and(|detail| detail.item.page() == crate::Page::Album(album.clone()))
        }
    };

    push_page(&view, Route::Album(a.clone()));
    push_page(&view, Route::Album(b.clone()));
    wait_for(detail.clone(), shows(b.clone()));
    close_top(&view, StackId::Desktop);
    wait_for(detail.clone(), shows(a.clone()));
    close_top(&view, StackId::Desktop);
    wait_for(detail.clone(), Option::is_none);

    // The top is gone: the one under it is shown.
    push_page(&view, Route::Album(a.clone()));
    push_page(&view, Route::Album(b.clone()));
    wait_for(detail.clone(), shows(b.clone()));
    catalog_command(&view, DeleteTracks(crate::DownloadScope::Albums(vec![b])));
    wait_for(detail, shows(a));
    let navigation = view.views.navigation.updates.clone();
    wait_for(navigation, |navigation| {
        navigation.stack(StackId::Desktop).len() == 1
    });
}

#[test]
fn an_item_gone_under_the_top_is_removed_when_uncovered() {
    use crate::CatalogCommand::*;
    use crate::{Route, StackId};

    let dir = tempfile::tempdir().unwrap();
    let app = open_with_storage(dir.path());
    let view = app_with_library(&app);
    let (a, b) = two_albums(&app, &view);
    let detail = view.views.detail.updates.clone();
    push_page(&view, Route::Album(a.clone()));
    push_page(&view, Route::Album(b.clone()));
    wait_for(view.views.navigation.updates.clone(), |navigation| {
        navigation.stack(StackId::Desktop).len() == 2
    });
    wait_for(detail.clone(), |detail| detail.is_some());
    catalog_command(&view, DeleteTracks(crate::DownloadScope::Albums(vec![a])));
    close_top(&view, StackId::Desktop);
    wait_for(detail, Option::is_none);
    wait_for(view.views.navigation.updates.clone(), |navigation| {
        navigation.stack(StackId::Desktop).is_empty()
    });
}

fn move_album_track(track: &crate::TrackRowViewModel, album: &str) -> crate::TrackEdit {
    crate::TrackEdit {
        track: track.id.clone(),
        field: crate::TrackField::Album,
        before: crate::TrackValue::Album(Some("A".into())),
        after: crate::TrackValue::Album(Some(album.into())),
    }
}

#[test]
fn a_pushed_album_or_tag_that_does_not_exist_is_removed() {
    use crate::{CatalogViewModel, Route, StackId};

    let dir = tempfile::tempdir().unwrap();
    let app = open_with_storage(dir.path());
    let view = app_with_library(&app);
    two_albums(&app, &view);
    let navigation = view.views.navigation.updates.clone();
    let emptied = |stack: StackId| {
        move |navigation: &crate::Navigation| {
            navigation.shown == Some(stack) && navigation.stack(stack).is_empty()
        }
    };

    push_page(&view, Route::Album(tape_core::AlbumId::from("gone")));
    wait_for(navigation.clone(), emptied(StackId::Desktop));
    assert!(view.views.detail.updates.borrow().is_none());

    // The Home stack lists Home; its page's tag is gone, so Home again.
    push_on(
        &view,
        StackId::Home,
        Route::Tag(tape_core::TagId::from("gone")),
    );
    wait_for(navigation, emptied(StackId::Home));
    wait_for(view.views.catalog.updates.clone(), |catalog| {
        matches!(catalog, CatalogViewModel::Home(_))
    });
}

#[test]
fn a_push_made_for_older_entries_is_dropped_and_a_second_back_does_nothing() {
    use crate::{CatalogCommand, Route, StackId};

    let dir = tempfile::tempdir().unwrap();
    let app = open_with_storage(dir.path());
    let view = app_with_library(&app);
    let (a, b) = two_albums(&app, &view);
    let navigation = view.views.navigation.updates.clone();
    open_album(&view, &a);
    let first = top_entry(&view);
    let version = navigation_version(&view, StackId::Desktop);
    let push = |version, album: &tape_core::AlbumId| CatalogCommand::Push {
        version,
        stack: StackId::Desktop,
        route: Route::Album(album.clone()),
        title: "title".to_owned(),
        track: None,
    };
    let close = |entry| CatalogCommand::Close {
        stack: StackId::Desktop,
        entry,
    };

    // Two pushes made for the same entries: the first applies, the second
    // (made for the stack without the first) is dropped. Showing a stack
    // does not make a push stale.
    catalog_command(&view, CatalogCommand::ShowStack(StackId::Home));
    catalog_command(&view, CatalogCommand::ShowStack(StackId::Desktop));
    catalog_command(&view, push(version, &b));
    catalog_command(&view, push(version, &a));
    let stack = wait_for(navigation.clone(), |navigation| {
        navigation.stack(StackId::Desktop).len() == 2
    });
    assert_ne!(stack.version(StackId::Desktop), version);

    // A second Back for the same page does nothing.
    let second = top_entry(&view);
    catalog_command(&view, close(second));
    catalog_command(&view, close(second));
    let stack = wait_for(navigation.clone(), |navigation| {
        navigation.stack(StackId::Desktop).len() == 1
    });
    assert_eq!(stack.top().unwrap().id, first);

    // Nothing of the stale commands is applied later.
    let version = navigation_version(&view, StackId::Desktop);
    catalog_command(&view, push(version, &b));
    let stack = wait_for(navigation, |navigation| {
        navigation.stack(StackId::Desktop).len() == 2
    });
    assert_eq!(stack.stack(StackId::Desktop)[0].id, first);
}

#[test]
fn a_catalog_query_error_keeps_the_catalog_and_detail_publications() {
    use crate::state::catalog_state::Shown;
    use crate::{Route, StackId};

    let dir = tempfile::tempdir().unwrap();
    let app = open_with_storage(dir.path());
    let view = app_with_library(&app);
    let (a, b) = two_albums(&app, &view);
    let catalog = view.views.catalog.updates.clone();
    let panel = view.views.detail.updates.clone();
    open_album(&view, &a);
    let opened = panel.borrow().clone();
    // The rail comes after the first rows (ADR 0012): keep the whole listing.
    wait_for(catalog.clone(), |view| !crate::catalog::needs_rail(view));
    let listing = catalog.borrow().clone();

    let state = app.app_state().unwrap();
    app.inner.runtime.block_on(async {
        let db = turso::Builder::new_local(state.library.catalog.db_path().to_str().unwrap())
            .experimental_materialized_views(true)
            .experimental_index_method(true)
            .build()
            .await
            .unwrap();
        // Fail the artist listing query while album details remain readable.
        db.connect()
            .unwrap()
            .execute("DROP VIEW artists", ())
            .await
            .unwrap();
    });
    let requested = crate::Page::Album(b.clone());
    state.update_catalog_state(|catalog| {
        catalog.show(Shown::Artists, false);
        let navigation = &mut catalog.navigation;
        let version = navigation.version(StackId::Desktop);
        navigation.push(version, StackId::Desktop, Route::Album(b), "B".into(), None);
    });
    wait_for(view.views.status.updates.clone(), |status| {
        status.last_error.is_some()
    });
    assert_eq!(*catalog.borrow(), listing);
    assert_eq!(*panel.borrow(), opened);
    assert_eq!(
        state.read_catalog_state(|catalog| catalog.navigation.stack(StackId::Desktop).len()),
        2
    );

    catalog_command(&view, full_library(GroupBy::Album, false));
    wait_for(panel, |panel| {
        panel
            .as_ref()
            .is_some_and(|panel| panel.item.page() == requested)
    });
    assert!(catalog.borrow().listing().is_some());
}

#[test]
fn deleting_the_tracks_of_the_album_open_removes_its_entry() {
    let dir = tempfile::tempdir().unwrap();
    let app = open_with_storage(dir.path());
    let view = app_with_library(&app);
    let library = open_library(&app);
    let on = |blob, album: &str| tape_core::ops::NewTrack {
        album: Some(album.to_owned()),
        ..plain_track(blob)
    };
    app.inner.runtime.block_on(async {
        (library.catalog)
            .register_tracks(vec![on(1, "Gone"), on(2, "Kept")])
            .await
            .unwrap();
    });
    let dispatch = |command| {
        view.commands
            .dispatch(crate::AppCommand::Catalog(command))
            .unwrap()
    };
    dispatch(full_library(GroupBy::Album, false));
    let albums = wait_for(
        view.views.catalog.updates.clone(),
        |catalog| matches!(catalog, crate::CatalogViewModel::Albums(albums) if albums.window.rows.len() == 2),
    );
    let crate::CatalogViewModel::Albums(albums) = albums else {
        unreachable!()
    };
    let gone = albums
        .window
        .rows
        .iter()
        .find(|album| album.title == "Gone")
        .unwrap();
    open_album(&view, &gone.id);

    dispatch(crate::CatalogCommand::DeleteTracks(
        crate::DownloadScope::Albums(vec![gone.id.clone()]),
    ));
    // Its entry goes without a command from the frontend; the listing stays.
    wait_for(view.views.navigation.updates.clone(), |navigation| {
        navigation.top().is_none()
    });
    wait_for(
        view.views.catalog.updates.clone(),
        |catalog| matches!(catalog, crate::CatalogViewModel::Albums(albums) if albums.window.rows.len() == 1),
    );
}

#[test]
fn deleting_every_file_refuses_when_a_recorded_library_cannot_be_read() {
    let dir = tempfile::tempdir().unwrap();
    let app = open_with_storage(dir.path());
    let view = app_with_library(&app);
    let file = local_track(&app, &view, 1, None);
    let _other = record_other_library(&app, &[], Some(b"not a database"));

    delete_all_files(&view);
    until("the refusal", || {
        last_error(&view).is_some_and(|error| error.contains("Cannot check"))
    });
    assert_untouched(&app, &view, &file);
    assert_eq!(view.views.downloads.updates.borrow().message, None);
}

/// Tracks 1 and 2 in the album "A", 3 in "B", their files here and
/// reported. Returns the album ids.
fn two_albums(app: &TapeApp, view: &AppCommandView) -> (tape_core::AlbumId, tape_core::AlbumId) {
    let in_album = |blob: u8, album: &str| tape_core::ops::NewTrack {
        album: Some(album.to_owned()),
        ..plain_track(blob)
    };
    for blob in 1..=3 {
        put(app, blob, present(), false);
    }
    let library = open_library(app);
    let tracks = app.inner.runtime.block_on(async {
        let tracks = library
            .catalog
            .register_tracks(vec![in_album(1, "A"), in_album(2, "A"), in_album(3, "B")])
            .await
            .unwrap();
        library
            .catalog
            .record_arrivals(Vec::new(), (1..=3).map(blob_text).collect())
            .await
            .unwrap();
        tracks
    });
    view.commands
        .dispatch(crate::AppCommand::Catalog(
            crate::CatalogCommand::RefreshLibrary,
        ))
        .unwrap();
    let album = |track: &tape_core::TrackId| {
        app.inner
            .runtime
            .block_on(library.catalog.track(track))
            .unwrap()
            .unwrap()
            .album_id
    };
    (album(&tracks[0]), album(&tracks[2]))
}

#[test]
fn deleting_an_albums_files_keeps_the_others_and_plans_say_so_first() {
    let dir = tempfile::tempdir().unwrap();
    let app = open_with_storage(dir.path());
    let view = app_with_library(&app);
    let (a, b) = two_albums(&app, &view);
    let scope = || crate::DownloadScope::Albums(vec![a.clone()]);
    // Nothing else has these files: the confirmation warns of two last
    // copies.
    let plan = app
        .inner
        .runtime
        .block_on(app.plan_removal(scope()))
        .unwrap();
    assert_eq!(
        plan,
        crate::RemovalPlan {
            scope_tracks: 2,
            local_tracks: 2,
            tracks: 2,
            bytes: 20,
            last_copies: 2,
            auto_kept: 0,
            playing: None,
        }
    );

    view.commands
        .dispatch(crate::AppCommand::Files(crate::FileCommand::DeleteFiles(
            scope(),
        )))
        .unwrap();
    let message = deletion_message(&view);
    assert!(
        message.starts_with("Deleted 2 downloaded files"),
        "{message}"
    );
    assert!(!has_row(&app, 1) && !has_row(&app, 2) && has_row(&app, 3));
    // The library's counts follow, not only the rows.
    wait_for(view.views.tags.updates.clone(), |tags| {
        tags.library_files.local == 1
    });
    let own = open_library(&app).catalog.device_id();
    assert!(holders(&app, &blob_text(1)).is_empty());
    assert_eq!(holders(&app, &blob_text(3)), [own]);

    // The albums' files, as the grid and the headers show them.
    let files = app
        .inner
        .runtime
        .block_on(
            open_library(&app)
                .catalog
                .album_files(&[a.clone(), b.clone()]),
        )
        .unwrap();
    assert_eq!((files[&a].tracks, files[&a].local), (2, 0));
    assert_eq!((files[&b].tracks, files[&b].local), (1, 1));
    // Downloading them again would fetch both.
    let plan = app
        .inner
        .runtime
        .block_on(app.plan_download(scope()))
        .unwrap();
    assert_eq!((plan.tracks, plan.bytes), (2, 20));
    assert!(plan.free_bytes.is_some());

    // What is left here, for the storage screen: album B only.
    let storage = app
        .inner
        .runtime
        .block_on(app.storage(crate::CollectionKind::Album))
        .unwrap();
    let albums: Vec<_> = (storage.collections.iter())
        .map(|album| {
            (
                album.id.clone(),
                album.name.clone(),
                album.files.local_bytes,
            )
        })
        .collect();
    assert_eq!(albums, [(b.0.clone(), "B".to_owned(), 10)]);
    assert_eq!(
        (storage.library.local, storage.library.local_bytes),
        (1, 10)
    );
    assert!(storage.free_bytes.is_some() && storage.total_bytes >= storage.free_bytes);
}

#[test]
fn deleting_an_album_deletes_its_tracks_and_their_local_files() {
    let dir = tempfile::tempdir().unwrap();
    let app = open_with_storage(dir.path());
    let view = app_with_library(&app);
    let (a, b) = two_albums(&app, &view);
    let catalog = view.views.catalog.updates.clone();
    catalog_command(&view, full_library(GroupBy::Track, false));
    wait_for(catalog.clone(), |shown| tracks_total(shown) == Some(3));
    // The plan counts the album's tracks, wherever their files are.
    let plan = app
        .inner
        .runtime
        .block_on(app.plan_removal(crate::DownloadScope::Albums(vec![a.clone()])))
        .unwrap();
    assert_eq!((plan.scope_tracks, plan.tracks), (2, 2));
    // No album is no track, not the whole library.
    let plan = |albums| {
        app.inner
            .runtime
            .block_on(app.plan_removal(crate::DownloadScope::Albums(albums)))
            .unwrap()
            .scope_tracks
    };
    assert_eq!(plan(vec![]), 0);
    assert_eq!(plan(vec![a.clone(), b.clone()]), 3);
    // Several albums' tracks come album after album, in the order asked.
    let ids = |pages: Vec<crate::Page>| {
        app.inner
            .runtime
            .block_on(app.collections_track_ids(pages))
            .unwrap()
    };
    let (of_a, of_b) = (
        ids(vec![crate::Page::Album(a.clone())]),
        ids(vec![crate::Page::Album(b.clone())]),
    );
    assert_eq!((of_a.len(), of_b.len()), (2, 1));
    assert_eq!(
        ids(vec![crate::Page::Album(b), crate::Page::Album(a.clone())]),
        [of_b, of_a].concat()
    );

    catalog_command(
        &view,
        crate::CatalogCommand::DeleteTracks(crate::DownloadScope::Albums(vec![a])),
    );
    wait_for(catalog, |shown| tracks_total(shown) == Some(1));
    let paths = app.inner.services.library_storage.as_ref();
    assert!(!paths.audio_path(&blob_text(1), None).exists());
    assert!(!paths.audio_path(&blob_text(2), None).exists());
    assert!(paths.audio_path(&blob_text(3), None).exists());
    assert!(!has_row(&app, 1) && !has_row(&app, 2) && has_row(&app, 3));
}

#[test]
fn adding_an_album_to_a_tag_adds_its_tracks() {
    let dir = tempfile::tempdir().unwrap();
    let app = open_with_storage(dir.path());
    let view = app_with_library(&app);
    let (a, _) = two_albums(&app, &view);
    dispatch(
        &view,
        crate::AppCommand::Tags(crate::TagCommand::CreateTag {
            name: "mix".to_owned(),
            with: None,
        }),
    );
    let tags = wait_for(view.views.tags.updates.clone(), |tags| tags.tags.len() == 1);
    let tag = tags.tags[0].id.clone();
    dispatch(
        &view,
        crate::AppCommand::Tags(crate::TagCommand::AddAlbumsToTag {
            tag_id: tag.clone(),
            album_ids: vec![a],
        }),
    );
    catalog_command(&view, full_library(GroupBy::Track, false));
    catalog_command(&view, tag_view(&view, Some(vec![tag])));
    wait_for(view.views.catalog.updates.clone(), |shown| {
        tracks_total(shown) == Some(2)
    });
}

#[test]
fn creating_a_tag_with_an_album_puts_its_tracks_in_it_at_once() {
    let dir = tempfile::tempdir().unwrap();
    let app = open_with_storage(dir.path());
    let view = app_with_library(&app);
    let (a, _) = two_albums(&app, &view);
    dispatch(
        &view,
        crate::AppCommand::Tags(crate::TagCommand::CreateTag {
            name: "mix".to_owned(),
            with: Some(crate::NewTagContent::Album(a)),
        }),
    );
    let tags = wait_for(view.views.tags.updates.clone(), |tags| tags.tags.len() == 1);
    let tag = tags.tags[0].id.clone();
    catalog_command(&view, full_library(GroupBy::Track, false));
    catalog_command(&view, tag_view(&view, Some(vec![tag])));
    wait_for(view.views.catalog.updates.clone(), |shown| {
        tracks_total(shown) == Some(2)
    });
}

#[test]
fn a_selection_of_tracks_or_a_file_is_planned_and_deleted_across_albums() {
    let dir = tempfile::tempdir().unwrap();
    let app = open_with_storage(dir.path());
    let view = app_with_library(&app);
    let (a, b) = two_albums(&app, &view);
    let library = open_library(&app);
    let first_of = |album: &tape_core::AlbumId| {
        let query = tape_core::TrackQuery {
            filter: tape_core::TrackFilter::album(album.clone()),
            ..tape_core::TrackQuery::new()
        };
        let rows = app
            .inner
            .runtime
            .block_on(library.catalog.track_view_rows(query))
            .unwrap();
        rows[0].track_id.clone()
    };
    let scope = || crate::DownloadScope::Tracks(vec![first_of(&a), first_of(&b)]);
    let plan = app
        .inner
        .runtime
        .block_on(app.plan_removal(scope()))
        .unwrap();
    assert_eq!((plan.tracks, plan.bytes, plan.last_copies), (2, 20, 2));
    // A file, as the downloads list shows it: its track.
    let plan = app
        .inner
        .runtime
        .block_on(app.plan_removal(crate::DownloadScope::Files(vec![blob_text(3)])))
        .unwrap();
    assert_eq!((plan.tracks, plan.bytes), (1, 10));

    view.commands
        .dispatch(crate::AppCommand::Files(crate::FileCommand::DeleteFiles(
            scope(),
        )))
        .unwrap();
    let message = deletion_message(&view);
    assert!(
        message.starts_with("Deleted 2 downloaded files"),
        "{message}"
    );
    // One of album A's two tracks stays, album B's only one goes.
    assert!(has_row(&app, 1) != has_row(&app, 2) && !has_row(&app, 3));
    let plan = app
        .inner
        .runtime
        .block_on(app.plan_download(scope()))
        .unwrap();
    assert_eq!((plan.tracks, plan.bytes), (2, 20));
}

#[test]
fn the_files_being_downloaded_are_read_again_when_the_library_opens() {
    let dir = tempfile::tempdir().unwrap();
    let app = open_with_storage(dir.path());
    let view = app_with_library(&app);
    let (a, b) = two_albums(&app, &view);
    // Track 1 is being downloaded; the table still says 3 is, from a run
    // that was killed.
    app.inner
        .runtime
        .block_on(app.device().store.files.set_status(
            tape_core::ops::BlobId([1; 32]),
            tape_storage::Status::Downloading,
        ))
        .unwrap();
    let library = open_library(&app);
    app.inner
        .runtime
        .block_on(library.catalog.set_downloading(&[blob_text(3)]))
        .unwrap();

    // What opening the library does: the table follows the storage.
    let _changes = app
        .inner
        .runtime
        .block_on(crate::files::downloads::open_downloading(
            &library,
            &app.device().row_changes,
            &app.device().pending_downloads,
        ));
    let (a_files, b_files) = {
        let files = app
            .inner
            .runtime
            .block_on(library.catalog.album_files(&[a.clone(), b.clone()]))
            .unwrap();
        (files[&a], files[&b])
    };
    assert_eq!((a_files.downloading, b_files.downloading), (1, 0));
    show_tracks(&view);
    view.commands
        .dispatch(crate::AppCommand::Catalog(
            crate::CatalogCommand::RefreshLibrary,
        ))
        .unwrap();
    wait_for(view.views.tags.updates.clone(), |tags| {
        tags.library_files.downloading == 1
    });
    wait_for(view.views.catalog.updates.clone(), |catalog| {
        track_rows(catalog)
            .iter()
            .any(|row| row.blob == Some(blob_text(1)) && row.file == crate::FileStatus::Downloading)
    });
    drop((view, library, app));

    // Started again: the row is settled by its file (not the right one: it
    // goes), and the table follows.
    let app = open_with_storage(dir.path());
    let view = app_view(&app);
    assert_eq!(file_row(&app, tape_core::ops::BlobId([1; 32])), None);
    assert_eq!(
        view.views.tags.updates.borrow().library_files.downloading,
        0
    );
}

/// The device's store tells that a download changed `blob`'s row.
fn row_change(app: &TapeApp, change: crate::files::downloads::RowChange) {
    let _ = app.device().row_changes.send(change);
}

/// How many tracks of the library its table says are being downloaded.
fn marked(app: &TapeApp, library: &crate::Library) -> u32 {
    let files = library
        .catalog
        .collection_files(&tape_core::TrackFilter::All);
    app.inner.runtime.block_on(files).unwrap().downloading
}

#[test]
fn the_library_marks_its_files_as_their_rows_change() {
    use crate::files::downloads::RowChange;
    let dir = tempfile::tempdir().unwrap();
    let app = open_with_storage(dir.path());
    let view = app_with_library(&app);
    let (a, _) = two_albums(&app, &view);
    let library = open_library(&app);

    row_change(&app, RowChange::Queued(vec![blob_text(1)]));
    wait_for(view.views.tags.updates.clone(), |tags| {
        tags.library_files.pending == 1
    });
    row_change(&app, RowChange::Began(blob_text(1)));
    until("a download marked", || marked(&app, &library) == 1);
    // And the views are read again (and pending cleared when download begins).
    wait_for(view.views.tags.updates.clone(), |tags| {
        tags.library_files.downloading == 1 && tags.library_files.pending == 0
    });
    row_change(&app, RowChange::Began(blob_text(3)));
    until("another marked", || marked(&app, &library) == 2);
    row_change(
        &app,
        RowChange::Finished(blob_text(1), tape_transfer::FileKind::Audio),
    );
    until("a finished one unmarked", || marked(&app, &library) == 1);
    let album = app
        .inner
        .runtime
        .block_on(library.catalog.album_files(std::slice::from_ref(&a)));
    assert_eq!(album.unwrap()[&a].downloading, 0);
    row_change(&app, RowChange::Abandoned(blob_text(3)));
    until("an abandoned one unmarked", || marked(&app, &library) == 0);
    wait_for(view.views.tags.updates.clone(), |tags| {
        tags.library_files.downloading == 0
    });
}

#[test]
fn changes_missed_set_the_table_from_the_storage_again() {
    use crate::files::downloads::RowChange;
    let dir = tempfile::tempdir().unwrap();
    let app = open_with_storage(dir.path());
    let view = app_with_library(&app);
    two_albums(&app, &view);
    let library = open_library(&app);
    // A channel of two: four changes make its receiver lag.
    let (changes, _) = tokio::sync::broadcast::channel(2);
    let receiver = app
        .inner
        .runtime
        .block_on(crate::files::downloads::open_downloading(
            &library,
            &changes,
            &app.device().pending_downloads,
        ));
    assert_eq!(marked(&app, &library), 0);
    // A row whose change was missed: only the storage says it.
    app.inner
        .runtime
        .block_on(
            (app.device().store.files).set_status(blob_text(3), tape_storage::Status::Downloading),
        )
        .unwrap();
    for change in [
        RowChange::Began(blob_text(1)),
        RowChange::Abandoned(blob_text(1)),
        RowChange::Began(blob_text(2)),
        RowChange::Abandoned(blob_text(2)),
    ] {
        changes.send(change).unwrap();
    }
    let (_, crate::tape::TapeState::App(state)) = app.current_session_state() else {
        panic!("expected the app");
    };
    crate::files::downloads::start_marks(&state, receiver, &app.inner.runtime);
    until("the missed row marked", || marked(&app, &library) == 1);
}

#[test]
fn a_closed_library_does_not_touch_the_next_one() {
    use crate::files::downloads::RowChange;
    let dir = tempfile::tempdir().unwrap();
    let app = open_with_storage(dir.path());
    let first_view = app_with_library(&app);
    two_albums(&app, &first_view);
    let first = open_library(&app);
    row_change(&app, RowChange::Began(blob_text(1)));
    until("the first library marked", || marked(&app, &first) == 1);

    // The first library closes, completely before the next state is in;
    // another opens, with tracks 1 and 3.
    let (_, crate::tape::TapeState::App(closing)) = app.current_session_state() else {
        panic!("expected the app");
    };
    app.enter_onboarding(app.device());
    assert!(closing.shutdown_finished());
    let sessions = app.watch_session();
    let StateView::Onboarding(onboarding) = app.view_state() else {
        panic!("expected onboarding");
    };
    onboarding
        .commands
        .dispatch(OnboardingCommand::CreateLibrary {
            name: "Other".to_owned(),
        })
        .unwrap();
    wait_for(sessions, |session| session.mode == TapeMode::App);
    let next = open_library(&app);
    assert_ne!(next.info.library_id, first.info.library_id);
    app.inner
        .runtime
        .block_on(
            next.catalog
                .register_tracks(vec![plain_track(1), plain_track(3)]),
        )
        .unwrap();

    // The next library's table follows the changes; the first one's no
    // longer does (it would count 2, then 0).
    row_change(&app, RowChange::Began(blob_text(3)));
    until("the next library marked", || marked(&app, &next) == 1);
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(marked(&app, &first), 1);
    row_change(&app, RowChange::Abandoned(blob_text(1)));
    row_change(
        &app,
        RowChange::Finished(blob_text(3), tape_transfer::FileKind::Audio),
    );
    until("the next library unmarked", || marked(&app, &next) == 0);
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(marked(&app, &first), 1);
}

#[test]
fn cancelling_replacement_keeps_the_list_and_internal_clicks_need_no_prompt() {
    let dir = tempfile::tempdir().unwrap();
    let (_app, view, players) = app_with_players(dir.path());
    let all = rows(&view);
    play(&view, &all[0]);
    let original = wait_for(view.views.tracklist.updates.clone(), |t| t.total_count == 3);
    play(&view, &all[1]);
    let pending = wait_for(view.views.tracklist.updates.clone(), |t| {
        t.replacement.is_some()
    });
    assert_eq!(pending.rows, original.rows);
    assert_eq!(pending.head, original.head);
    let current = players.handle(0).current();
    dispatch(
        &view,
        crate::AppCommand::Playback(crate::PlaybackCommand::ConfirmTracklistReplacement {
            request_id: pending.replacement.unwrap(),
            replace: false,
        }),
    );
    let cancelled = wait_for(view.views.tracklist.updates.clone(), |t| {
        t.replacement.is_none()
    });
    assert_eq!(cancelled.rows, original.rows);
    assert_eq!(cancelled.head, original.head);
    assert_eq!(players.handle(0).current(), current);
    dispatch(
        &view,
        crate::AppCommand::Playback(crate::PlaybackCommand::ActivateTracklistEntry {
            version: cancelled.version,
            position: 2,
            play: true,
        }),
    );
    let last = wait_for(view.views.tracklist.updates.clone(), |t| t.head == Some(2));
    assert_eq!(last.replacement, None);
    play(&view, &all[0]);
    let replaced = wait_for(view.views.tracklist.updates.clone(), |t| t.head == Some(0));
    assert_eq!(replaced.total_count, 3);
    assert_eq!(replaced.replacement, None);
}

#[test]
fn play_track_now_starts_an_empty_list_and_keeps_the_existing_queue() {
    use crate::{AppCommand, PlaybackCommand};
    use tape_player::PlayerState;
    let dir = tempfile::tempdir().unwrap();
    let (_app, view, players) = app_with_players(dir.path());
    let all = rows(&view);
    let play_now = |id: &tape_core::TrackId| {
        dispatch(
            &view,
            AppCommand::Playback(PlaybackCommand::PlayTrackNow(id.clone())),
        );
    };

    play_now(&all[0].id);
    let initial = wait_for(view.views.tracklist.updates.clone(), |t| t.total_count == 1);
    assert_eq!(initial.head, Some(0));
    assert_eq!(initial.rows[0].id, all[0].id);

    let player = players.handle(0);
    until("first clicked track playing", || {
        player.state() == PlayerState::Playing
            && player.current() == tape_core::ops::TrackId::try_from(&all[0].id).ok()
    });

    let (_, queued) = play_with_a_queue(&view, &players);
    dispatch(&view, AppCommand::Playback(PlaybackCommand::Pause));
    until("playback paused", || player.state() == PlayerState::Paused);
    play_now(&all[2].id);
    let advanced = wait_for(view.views.tracklist.updates.clone(), |t| {
        t.total_count == 7 || t.replacement.is_some()
    });
    assert_eq!(advanced.replacement, None);
    assert_eq!(advanced.head, Some(1));
    assert_eq!(
        advanced.rows.iter().map(|row| &row.id).collect::<Vec<_>>(),
        [
            &all[0].id, &all[2].id, &queued[0], &queued[1], &queued[2], &all[1].id, &all[2].id
        ],
    );
    assert_eq!(queued_ids(&view), queued);
    until("clicked track playing", || {
        player.state() == PlayerState::Playing
            && player.current() == tape_core::ops::TrackId::try_from(&all[2].id).ok()
    });

    dispatch(&view, AppCommand::Playback(PlaybackCommand::Skip));
    until("first queued track playing", || {
        player.current() == tape_core::ops::TrackId::try_from(&queued[0]).ok()
    });
}

#[test]
fn a_queue_edit_invalidates_the_old_replacement_answer() {
    let dir = tempfile::tempdir().unwrap();
    let (app, view, players) = app_with_players(dir.path());
    let all = rows(&view);
    play(&view, &all[0]);
    wait_for(view.views.tracklist.updates.clone(), |t| t.total_count == 3);
    play(&view, &all[1]);
    let pending = wait_for(view.views.tracklist.updates.clone(), |t| {
        t.replacement.is_some()
    });
    dispatch(
        &view,
        crate::AppCommand::Playback(crate::PlaybackCommand::AddToQueue(
            crate::QueueSource::Track(all[2].id.clone()),
        )),
    );
    wait_for(view.views.tracklist.updates.clone(), |t| {
        t.queue_len == 1 && t.replacement.is_none()
    });
    let (_, crate::tape::TapeState::App(state)) = app.current_session_state() else {
        panic!("app")
    };
    app.inner
        .runtime
        .block_on(crate::playback::handle(
            &state,
            crate::playback::PlaybackRequest::Confirm {
                request_id: pending.replacement.unwrap(),
                replace: true,
            },
        ))
        .unwrap();
    assert_eq!(queued_ids(&view), [all[2].id.clone()]);
    assert_eq!(
        players.handle(0).current(),
        Some(tape_core::ops::TrackId::try_from(&all[0].id).unwrap())
    );
}

#[test]
fn restarting_restores_the_tracklist_and_waits_for_user_play() {
    let dir = tempfile::tempdir().unwrap();
    let (app, view, players) = app_with_players(dir.path());
    let (_all, _) = play_with_a_queue(&view, &players);
    dispatch(
        &view,
        crate::AppCommand::Playback(crate::PlaybackCommand::ActivateTracklistEntry {
            version: tracklist_version(&view),
            position: 1,
            play: true,
        }),
    );
    let saved = wait_for(view.views.tracklist.updates.clone(), |t| t.head == Some(1));
    app.shutdown();
    drop(view);
    drop(app);
    let players = Arc::new(SimPlayers::default());
    let app = open_app(
        TapeAppConfig::new("test-device", dir.path().join("tape.db")),
        TapeAppServices {
            player: players.clone(),
            ..storage_services(dir.path(), Some(Arc::default()))
        },
    );
    let StateView::App(view) = app.view_state() else {
        panic!("app")
    };
    let restored = wait_for(view.views.tracklist.updates.clone(), |t| t.total_count == 6);
    assert_eq!(restored.head, saved.head);
    assert_eq!(restored.rows, saved.rows);
    assert_eq!(restored.queue_len, saved.queue_len);
    assert_eq!(players.made(), 0);
    dispatch(
        &view,
        crate::AppCommand::Playback(crate::PlaybackCommand::TogglePlayback),
    );
    until("restored playback", || {
        players.made() == 1
            && players.handle(0).current()
                == Some(tape_core::ops::TrackId::try_from(&saved.rows[1].id).unwrap())
    });
}

#[test]
fn clearing_the_tracklist_from_the_ui_keeps_the_current_song_playing() {
    let dir = tempfile::tempdir().unwrap();
    let (_app, view, players) = app_with_players(dir.path());
    let (all, _) = play_with_a_queue(&view, &players);
    wait_for(view.views.player.updates.clone(), Option::is_some);
    dispatch(
        &view,
        crate::AppCommand::Playback(crate::PlaybackCommand::Seek {
            version: player_version(&view),
            position_ms: 400,
        }),
    );
    until("seek", || players.handle(0).position_ms() == 400);
    dispatch(
        &view,
        crate::AppCommand::Playback(crate::PlaybackCommand::ClearTracklist),
    );
    let cleared = wait_for(view.views.tracklist.updates.clone(), |t| {
        t.total_count == 1 && t.queue_len == 0
    });
    assert_eq!(cleared.rows[0].id, all[0].id);
    assert_eq!(cleared.head, Some(0));
    assert_eq!(
        players.handle(0).current(),
        Some(tape_core::ops::TrackId::try_from(&all[0].id).unwrap())
    );
    assert_eq!(players.handle(0).position_ms(), 400);
    assert_eq!(players.handle(0).state(), tape_player::PlayerState::Playing);
}

#[test]
fn catalog_play_buttons_work_from_grouped_views_and_skip_missing_files() {
    for grouped in [true, false] {
        let dir = tempfile::tempdir().unwrap();
        let (_app, view, players) = app_with_players(dir.path());
        let all = rows(&view);
        let crate::FileStatus::Local(path) = &all[1].file else {
            unreachable!()
        };
        std::fs::remove_file(path).unwrap();
        dispatch(
            &view,
            crate::AppCommand::Catalog(crate::CatalogCommand::RefreshLibrary),
        );
        wait_for(view.views.catalog.updates.clone(), |catalog| {
            track_rows(catalog)[1].file == crate::FileStatus::Missing
        });
        if grouped {
            dispatch(
                &view,
                crate::AppCommand::Catalog(full_library(GroupBy::Artist, false)),
            );
            wait_for(view.views.catalog.updates.clone(), |catalog| {
                matches!(catalog, crate::CatalogViewModel::Artists(_))
            });
        } else {
            let version = catalog_version(&view);
            dispatch(
                &view,
                crate::AppCommand::Catalog(crate::CatalogCommand::SetRange {
                    version,
                    range: 1..2,
                }),
            );
            wait_for(view.views.catalog.updates.clone(), |catalog| {
                track_rows(catalog).len() == 1
            });
        }
        dispatch(
            &view,
            crate::AppCommand::Playback(crate::PlaybackCommand::Play {
                version: catalog_version(&view),
                order: if grouped {
                    crate::Order::Random
                } else {
                    crate::Order::Canonic
                },
            }),
        );
        until("the catalog's player window", || {
            players.made() == 1 && !players.handle(0).windows().is_empty()
        });
        let given: Vec<_> = players
            .handle(0)
            .items_given()
            .into_iter()
            .map(|item| tape_core::TrackId::from(item.track))
            .collect();
        assert!(given.contains(&all[0].id));
        assert!(given.contains(&all[2].id));
        assert!(!given.contains(&all[1].id));
        let tracklist = wait_for(view.views.tracklist.updates.clone(), |list| {
            list.total_count > 0
        });
        assert_eq!(tracklist.total_count, 2);
    }
}

#[test]
fn catalog_playback_and_download_plans_share_the_tag_intersection() {
    let dir = tempfile::tempdir().unwrap();
    let (app, view, players) = app_with_players(dir.path());
    let all = rows(&view);
    for name in ["one", "two"] {
        dispatch(
            &view,
            crate::AppCommand::Tags(crate::TagCommand::CreateTag {
                name: name.into(),
                with: Some(crate::NewTagContent::Track(all[0].id.clone())),
            }),
        );
    }
    let tags = wait_for(view.views.tags.updates.clone(), |tags| tags.tags.len() == 2);
    let ids: Vec<_> = tags.tags.iter().map(|tag| tag.id.clone()).collect();
    for (i, id) in ids.iter().enumerate() {
        dispatch(
            &view,
            crate::AppCommand::Tags(crate::TagCommand::AddTracksToTag {
                tag_id: id.clone(),
                track_ids: vec![all[i + 1].id.clone()],
            }),
        );
    }
    wait_for(view.views.tags.updates.clone(), |tags| {
        tags.tags.iter().all(|tag| tag.files.tracks == 2)
    });
    dispatch(
        &view,
        crate::AppCommand::Catalog(tag_view(&view, Some(ids.clone()))),
    );
    let filtered = wait_for(view.views.catalog.updates.clone(), |catalog| {
        tracks_total(catalog) == Some(1)
    });
    let removal = app
        .inner
        .runtime
        .block_on(app.plan_removal(crate::DownloadScope::Tags(ids)))
        .unwrap();
    assert_eq!(removal.tracks, 1);
    let crate::CatalogViewModel::Tracks(filtered) = filtered else {
        unreachable!()
    };
    assert_eq!(
        filtered.window.metadata.totals.downloaded_bytes,
        removal.bytes
    );
    assert_eq!(
        filtered.window.metadata.totals.duration_seconds,
        all[0].duration_ms.unwrap_or(0) / 1000
    );

    dispatch(
        &view,
        crate::AppCommand::Playback(crate::PlaybackCommand::Play {
            version: catalog_version(&view),
            order: crate::Order::Canonic,
        }),
    );
    until("filtered catalog's player window", || {
        players.made() == 1 && !players.handle(0).windows().is_empty()
    });
    let given: Vec<_> = players
        .handle(0)
        .items_given()
        .into_iter()
        .map(|item| tape_core::TrackId::from(item.track))
        .collect();
    assert_eq!(given, [all[0].id.clone()]);
}

#[test]
fn metadata_api_reads_remote_tracks_edits_without_audio_and_refreshes_views() {
    let dir = tempfile::tempdir().unwrap();
    let app = open_with_storage(dir.path());
    let view = app_with_library(&app);
    let catalog = library_catalog(&app);
    let ids = app
        .inner
        .runtime
        .block_on(catalog.register_tracks(vec![plain_track(1)]))
        .unwrap();
    let loaded = app
        .inner
        .runtime
        .block_on(app.track_details(ids.clone()))
        .unwrap();
    assert_eq!(loaded.len(), 1);
    assert!(!loaded[0].local);
    let patch = crate::TrackEdit {
        track: ids[0].clone(),
        field: crate::TrackField::Title,
        before: crate::TrackValue::Title(loaded[0].track.title.clone()),
        after: crate::TrackValue::Title("Edited remotely".into()),
    };
    let outcome = app
        .inner
        .runtime
        .block_on(app.edit_tracks(vec![patch.clone()]))
        .unwrap();
    assert_eq!(outcome.written, 1);
    wait_for(view.views.catalog.updates, |view| match view {
        crate::CatalogViewModel::Tracks(tracks) => tracks
            .window
            .rows
            .iter()
            .any(|t| t.title == "Edited remotely"),
        _ => false,
    });
    assert_eq!(
        app.inner
            .runtime
            .block_on(app.edit_tracks(vec![patch]))
            .unwrap()
            .conflicts
            .len(),
        1
    );
    let report = app.inner.runtime.block_on(app.scan_library()).unwrap();
    assert_eq!(report.scanned, 1);
    assert_eq!(
        app.inner
            .runtime
            .block_on(app.track_details(ids.clone()))
            .unwrap()[0]
            .track
            .blob_id,
        loaded[0].track.blob_id
    );
    app.enter_onboarding(app.device());
    assert!(app.inner.runtime.block_on(app.track_details(ids)).is_err());
}

#[test]
fn cover_details_read_the_original_file_and_are_none_when_it_is_not_here() {
    let dir = tempfile::tempdir().unwrap();
    let app = open_with_storage(dir.path());
    app_with_library(&app);
    let mut png = std::io::Cursor::new(Vec::new());
    image::RgbImage::new(7, 5)
        .write_to(&mut png, image::ImageFormat::Png)
        .unwrap();
    let png = png.into_inner();
    let blob = real_file(&app, &png, true);

    let details = app
        .inner
        .runtime
        .block_on(app.cover_details(blob))
        .unwrap()
        .unwrap();
    assert_eq!(
        (details.width, details.height, details.size_bytes),
        (7, 5, png.len() as u64)
    );
    assert_eq!(details.format.as_deref(), Some("PNG"));
    assert!(
        app.inner
            .runtime
            .block_on(app.cover_details(blob_text(9)))
            .unwrap()
            .is_none()
    );
}

#[test]
fn artwork_edits_after_join_download_new_images_without_audio() {
    let laptop_dir = tempfile::tempdir().unwrap();
    let phone_dir = tempfile::tempdir().unwrap();
    let laptop = open_networked(laptop_dir.path(), "Laptop");
    let phone = open_networked(phone_dir.path(), "Phone");
    let laptop_view = app_with_library(&laptop);
    let (audio, old_cover) = track_with_cover(&laptop);
    let _phone_view = invite_and_join(&laptop, &laptop_view, &phone);
    until_synced("initial cover and completed join", || {
        has_file(&phone, old_cover)
    });
    let bytes = vec![43; 1234];
    let new_cover = real_file(&laptop, &bytes, true);
    set_cover(&laptop, new_cover, bytes.len() as u64);
    until_synced("edited artwork on existing member", || {
        file_row(&phone, new_cover).is_some_and(|f| f.status == present())
    });
    assert!(file_row(&phone, audio).is_none());
}

#[test]
fn playing_track_metadata_and_late_artwork_refresh_without_restarting_audio() {
    let dir = tempfile::tempdir().unwrap();
    let (app, view, players) = app_with_players(dir.path());
    let row = rows(&view)[0].clone();
    play(&view, &row);
    wait_for(view.views.player.updates.clone(), |p| {
        p.as_ref()
            .is_some_and(|p| p.track_id.as_ref() == Some(&row.id))
    });
    let catalog = library_catalog(&app);
    let track = app
        .inner
        .runtime
        .block_on(catalog.track(&row.id))
        .unwrap()
        .unwrap();
    let picture = png(40, 30);
    let cover = tape_core::BlobId(*blake3::hash(&picture).as_bytes());
    let patch = vec![
        crate::TrackEdit {
            track: row.id.clone(),
            field: crate::TrackField::Title,
            before: track.field(crate::TrackField::Title),
            after: crate::TrackValue::Title("Now edited".into()),
        },
        crate::TrackEdit {
            track: row.id.clone(),
            field: crate::TrackField::Cover,
            before: track.field(crate::TrackField::Cover),
            after: crate::TrackValue::Cover(Some(tape_core::ops::Cover {
                blob: cover,
                size: picture.len() as u64,
            })),
        },
    ];
    assert_eq!(
        app.inner
            .runtime
            .block_on(app.edit_tracks(patch))
            .unwrap()
            .written,
        2
    );
    wait_for(view.views.player.updates.clone(), |p| {
        p.as_ref()
            .is_some_and(|p| p.title == "Now edited" && p.artwork.is_none())
    });
    assert_eq!(real_file(&app, &picture, true), cover);
    app.device()
        .row_changes
        .send(crate::files::downloads::RowChange::Finished(
            cover,
            tape_transfer::FileKind::Artwork,
        ))
        .unwrap();
    wait_for(view.views.player.updates.clone(), |p| {
        p.as_ref().is_some_and(|p| {
            p.title == "Now edited"
                && (p.artwork.as_ref())
                    .and_then(|artwork| artwork.path(64))
                    .is_some_and(|p| p.exists())
        })
    });
    // The tracklist shows the edit and the late artwork of its rows too.
    wait_for(view.views.tracklist.updates.clone(), |t| {
        t.rows.iter().any(|r| {
            r.id == row.id
                && r.title == "Now edited"
                && (r.artwork.as_ref())
                    .and_then(|artwork| artwork.path(64))
                    .is_some_and(|p| p.exists())
        })
    });
    assert_eq!(players.made(), 1);
    assert_eq!(
        players.handle(0).current(),
        Some(tape_core::ops::TrackId::try_from(&row.id).unwrap())
    );
}

fn tracks_sort_and_total(
    catalog: &crate::CatalogViewModel,
) -> Option<(crate::TrackSortSpec, usize)> {
    match catalog {
        crate::CatalogViewModel::Tracks(view) => {
            Some((view.sort, view.window.metadata.total_count))
        }
        _ => None,
    }
}

#[test]
fn changing_range_reuses_count_until_the_library_is_refreshed() {
    use crate::{CatalogCommand, CatalogViewModel};
    let (_dir, app, view) = app_with_two_local_tracks();
    let updates = view.views.catalog.updates.clone();
    catalog_command(&view, CatalogCommand::RefreshLibrary);
    wait_for(updates.clone(), |shown| tracks_total(shown) == Some(4));

    // Write directly to the active catalog so only RefreshLibrary invalidates
    // the projection. A count query on SetRange would already see five tracks.
    let catalog = library_catalog(&app);
    app.inner
        .runtime
        .block_on(catalog.register_tracks(vec![plain_track(5)]))
        .unwrap();
    let version = updates.borrow().version();
    catalog_command(
        &view,
        CatalogCommand::SetRange {
            version,
            range: 1..2,
        },
    );
    let paged = wait_for(
        updates.clone(),
        |shown| matches!(shown, CatalogViewModel::Tracks(tracks) if tracks.window.metadata.visible_range == (1..2)),
    );
    assert_eq!(tracks_total(&paged), Some(4));

    catalog_command(&view, CatalogCommand::RefreshLibrary);
    wait_for(updates, |shown| tracks_total(shown) == Some(5));
}

#[test]
fn albums_and_artists_load_only_their_window_and_the_rail_follows_the_sort() {
    use crate::{CatalogCommand, CatalogViewModel, SortValue};
    use tape_core::{AlbumSort, AlbumSortOrder};
    let (_dir, _app, view) = app_with_two_local_tracks();
    let catalog = view.views.catalog.updates.clone();
    let titles = |titles: &[&str]| -> Vec<Option<SortValue>> {
        titles
            .iter()
            .map(|title| Some(SortValue::Text((*title).to_owned())))
            .collect()
    };

    catalog_command(&view, CatalogCommand::RefreshLibrary);
    catalog_command(&view, full_library(GroupBy::Album, false));
    let albums = |shown: &CatalogViewModel| match shown {
        CatalogViewModel::Albums(albums) => Some(albums.clone()),
        _ => None,
    };
    let all = wait_for(catalog.clone(), |shown| {
        albums(shown).is_some_and(|albums| {
            albums.window.rows.len() == 3 && !albums.window.metadata.rail.ticks.is_empty()
        })
    });
    let all = albums(&all).unwrap().window;
    assert_eq!((all.metadata.total_count, all.metadata.rail.step), (3, 1));
    assert_eq!(
        all.metadata.rail.ticks,
        titles(&["Artist", "Artist", "Artist"])
    );
    // The rows around the ticks come with the rail, at their indices.
    assert_eq!(
        all.rail_rows
            .iter()
            .map(|sample| (sample.index, &sample.row))
            .collect::<Vec<_>>(),
        all.rows.iter().enumerate().collect::<Vec<_>>()
    );

    // Paging reads the rows asked for, and the rail and version stay.
    let albums_version = all.metadata.version;
    catalog_command(
        &view,
        CatalogCommand::SetRange {
            version: albums_version,
            range: 1..3,
        },
    );
    let paged = wait_for(catalog.clone(), |shown| {
        albums(shown).is_some_and(|albums| albums.window.metadata.visible_range == (1..3))
    });
    let paged = albums(&paged).unwrap().window;
    assert_eq!(paged.metadata.version, albums_version);
    assert_eq!(&*paged.rows, &all.rows[1..]);
    assert_eq!(
        (paged.metadata.total_count, paged.metadata.rail),
        (3, all.metadata.rail)
    );
    assert!(std::sync::Arc::ptr_eq(&paged.rail_rows, &all.rail_rows));
    catalog_command(
        &view,
        CatalogCommand::SetRange {
            version: albums_version,
            range: 2..3,
        },
    );
    let paged = wait_for(catalog.clone(), |shown| {
        albums(shown).is_some_and(|albums| albums.window.metadata.visible_range == (2..3))
    });
    assert_eq!(&*albums(&paged).unwrap().window.rows, &all.rows[2..]);

    // Another sort restarts the rows at the top with the initial window
    // length, and has its own rail and version.
    let by_title = AlbumSortOrder::new(AlbumSort::Title, true);
    catalog_command(
        &view,
        CatalogCommand::SortAlbums {
            version: albums_version,
            first: by_title,
        },
    );
    let sorted = wait_for(catalog.clone(), |shown| {
        albums(shown).is_some_and(|albums| {
            albums.sort[0] == by_title && !albums.window.metadata.rail.ticks.is_empty()
        })
    });
    let sorted = albums(&sorted).unwrap().window;
    assert_ne!(sorted.metadata.version, albums_version);
    assert_eq!(
        (sorted.metadata.visible_range, sorted.rows.len()),
        (0..3, 3)
    );
    assert_eq!(
        sorted.metadata.rail.ticks,
        titles(&["Disc", "Far", "Unknown album"])
    );

    catalog_command(&view, full_library(GroupBy::Artist, false));
    let artists_initial = wait_for(catalog.clone(), |shown| {
        matches!(shown, CatalogViewModel::Artists(_))
    });
    let artists_version = artists_initial.version();
    catalog_command(
        &view,
        CatalogCommand::SetRange {
            version: artists_version,
            range: 1..2,
        },
    );
    let artists = wait_for(catalog.clone(), |shown| {
        matches!(shown, CatalogViewModel::Artists(artists)
            if artists.window.metadata.visible_range == (1..2) && !artists.window.metadata.rail.ticks.is_empty())
    });
    let CatalogViewModel::Artists(artists) = artists else {
        unreachable!()
    };
    let artists = artists.window;
    assert_eq!((artists.metadata.total_count, artists.rows.len()), (2, 1));
    assert_eq!(artists.rows[0].name, "Other");
    assert_eq!(artists.metadata.rail.ticks, titles(&["Artist", "Other"]));

    // Returning to albums then back to artists restores each remembered range.
    catalog_command(&view, full_library(GroupBy::Album, false));
    wait_for(catalog.clone(), |shown| {
        albums(shown).is_some_and(|albums| albums.window.metadata.visible_range == (0..3))
    });
    catalog_command(&view, full_library(GroupBy::Artist, false));
    let artists_again = wait_for(catalog, |shown| {
        matches!(shown, CatalogViewModel::Artists(artists)
            if artists.window.metadata.visible_range == (1..2))
    });
    let CatalogViewModel::Artists(artists_again) = artists_again else {
        unreachable!()
    };
    assert_eq!(artists_again.window.rows[0].name, "Other");
}

#[test]
fn returning_to_a_listing_that_shrank_clamps_its_remembered_range() {
    use crate::{CatalogCommand, CatalogViewModel, TagCommand};
    let (_dir, _app, view) = app_with_two_local_tracks();
    let catalog = view.views.catalog.updates.clone();
    let tags = view.views.tags.updates.clone();
    catalog_command(&view, CatalogCommand::RefreshLibrary);
    let initial = wait_for(catalog.clone(), |shown| tracks_total(shown) == Some(4));
    let track_ids: Vec<_> = track_rows(&initial).into_iter().map(|r| r.id).collect();

    dispatch(
        &view,
        crate::AppCommand::Tags(TagCommand::CreateTag {
            name: "Short".into(),
            with: None,
        }),
    );
    let tag_id = wait_for(tags, |view| !view.tags.is_empty()).tags[0]
        .id
        .clone();
    dispatch(
        &view,
        crate::AppCommand::Tags(TagCommand::AddTracksToTag {
            tag_id: tag_id.clone(),
            track_ids: track_ids[..3].to_vec(),
        }),
    );
    catalog_command(&view, tag_view(&view, Some(vec![tag_id.clone()])));
    let tagged = wait_for(
        catalog.clone(),
        |shown| matches!(shown, CatalogViewModel::Tracks(tracks) if tracks.window.metadata.total_count == 3),
    );
    let tag_version = tagged.version();
    catalog_command(
        &view,
        CatalogCommand::SetRange {
            version: tag_version,
            range: 2..3,
        },
    );
    wait_for(
        catalog.clone(),
        |shown| matches!(shown, CatalogViewModel::Tracks(tracks) if tracks.window.metadata.visible_range == (2..3)),
    );

    // Switch away, shrink the tag to 1 track, and return.
    catalog_command(&view, tag_view(&view, None));
    wait_for(catalog.clone(), |shown| tracks_total(shown) == Some(4));
    for track_id in &track_ids[1..3] {
        dispatch(
            &view,
            crate::AppCommand::Tags(TagCommand::ToggleTrackTag {
                track_id: track_id.clone(),
                tag_id: tag_id.clone(),
            }),
        );
    }
    catalog_command(&view, tag_view(&view, Some(vec![tag_id])));
    let clamped = wait_for(
        catalog,
        |shown| matches!(shown, CatalogViewModel::Tracks(tracks) if tracks.window.metadata.total_count == 1),
    );
    let CatalogViewModel::Tracks(clamped) = clamped else {
        unreachable!()
    };
    assert_eq!(clamped.window.metadata.visible_range, 0..1);
    assert_eq!(clamped.window.rows.len(), 1);
}

fn albums_sort(catalog: &crate::CatalogViewModel) -> Option<crate::AlbumSortSpec> {
    match catalog {
        crate::CatalogViewModel::Albums(view) => Some(view.sort),
        _ => None,
    }
}

fn full_library(group: GroupBy, _local_only: bool) -> crate::CatalogCommand {
    crate::CatalogCommand::Show(RequestType::FullLibrary(group))
}

#[test]
fn removing_tracks_from_a_tag_keeps_the_others_and_the_tracks() {
    use crate::{CatalogCommand, CatalogViewModel, TagCommand};
    let (_dir, _app, view) = app_with_two_local_tracks();
    let catalog = view.views.catalog.updates.clone();
    let tags = view.views.tags.updates.clone();
    catalog_command(&view, CatalogCommand::RefreshLibrary);
    let initial = wait_for(catalog.clone(), |shown| tracks_total(shown) == Some(4));
    let track_ids: Vec<_> = track_rows(&initial).into_iter().map(|r| r.id).collect();

    dispatch(
        &view,
        crate::AppCommand::Tags(TagCommand::CreateTag {
            name: "Trip".into(),
            with: None,
        }),
    );
    let tag_id = wait_for(tags, |view| !view.tags.is_empty()).tags[0]
        .id
        .clone();
    dispatch(
        &view,
        crate::AppCommand::Tags(TagCommand::AddTracksToTag {
            tag_id: tag_id.clone(),
            track_ids: track_ids[..3].to_vec(),
        }),
    );
    catalog_command(&view, tag_view(&view, Some(vec![tag_id.clone()])));
    wait_for(
        catalog.clone(),
        |shown| matches!(shown, CatalogViewModel::Tracks(tracks) if tracks.window.metadata.total_count == 3),
    );

    dispatch(
        &view,
        crate::AppCommand::Tags(TagCommand::RemoveTracksFromTag {
            tag_id: tag_id.clone(),
            track_ids: track_ids[..2].to_vec(),
        }),
    );
    let left = wait_for(
        catalog.clone(),
        |shown| matches!(shown, CatalogViewModel::Tracks(tracks) if tracks.window.metadata.total_count == 1),
    );
    let left: Vec<_> = track_rows(&left).into_iter().map(|r| r.id).collect();
    assert_eq!(left, vec![track_ids[2].clone()]);

    // The tracks themselves stay in the library.
    catalog_command(&view, tag_view(&view, None));
    wait_for(catalog, |shown| tracks_total(shown) == Some(4));
}

fn tag_view(view: &AppCommandView, ids: Option<Vec<tape_core::TagId>>) -> crate::CatalogCommand {
    match ids {
        Some(ids) => crate::CatalogCommand::Show(RequestType::TagView(TagSelection::new(ids))),
        None => full_library(
            view.views.settings.updates.borrow().all_music_group_by,
            false,
        ),
    }
}

fn sort_tracks(view: &AppCommandView, first: tape_core::TrackSortOrder) {
    let version = catalog_version(view);
    catalog_command(view, crate::CatalogCommand::SortTracks { version, first });
}

fn sort_albums(view: &AppCommandView, first: tape_core::AlbumSortOrder) {
    let version = catalog_version(view);
    catalog_command(view, crate::CatalogCommand::SortAlbums { version, first });
}

fn catalog_command(view: &AppCommandView, command: crate::CatalogCommand) {
    dispatch(view, crate::AppCommand::Catalog(command));
}

/// Push a page on the desktop stack.
fn push_page(view: &AppCommandView, route: crate::Route) {
    push_on(view, crate::StackId::Desktop, route);
}

/// Show `stack` and push `route` on it.
fn push_on(view: &AppCommandView, stack: crate::StackId, route: crate::Route) {
    catalog_command(view, crate::CatalogCommand::ShowStack(stack));
    let version = navigation_version(view, stack);
    let command = crate::CatalogCommand::Push {
        version,
        stack,
        route,
        title: "title".to_owned(),
        track: None,
    };
    catalog_command(view, command);
    // The next push is made for the entries this one made.
    wait_for(view.views.navigation.updates.clone(), |navigation| {
        navigation.version(stack) != version
    });
}

/// The version of `stack` last published.
fn navigation_version(view: &AppCommandView, stack: crate::StackId) -> crate::NavigationVersion {
    view.views.navigation.updates.borrow().version(stack)
}

/// The id of the top entry of the stack shown, once there is one.
fn top_entry(view: &AppCommandView) -> crate::EntryId {
    wait_for(view.views.navigation.updates.clone(), |navigation| {
        navigation.top().is_some()
    })
    .top()
    .unwrap()
    .id
}

/// Close the top entry of the stack shown.
fn close_top(view: &AppCommandView, stack: crate::StackId) {
    let entry = top_entry(view);
    catalog_command(view, crate::CatalogCommand::Close { stack, entry });
}

/// Open the album on the desktop stack and wait for its detail.
fn open_album(view: &AppCommandView, id: &tape_core::AlbumId) -> crate::AlbumViewModel {
    push_page(view, crate::Route::Album(id.clone()));
    let detail = wait_for(
        view.views.detail.updates.clone(),
        |detail| matches!(detail, Some(crate::Detail { item: crate::DetailViewModel::Album(album), .. }) if album.id == *id),
    );
    let Some(crate::Detail {
        item: crate::DetailViewModel::Album(album),
        ..
    }) = detail
    else {
        unreachable!()
    };
    album
}

/// Open the artist on the desktop stack and wait for its detail.
fn open_artist(view: &AppCommandView, id: &tape_core::ArtistId) -> crate::ArtistViewModel {
    push_page(view, crate::Route::Artist(id.clone()));
    let detail = wait_for(
        view.views.detail.updates.clone(),
        |detail| matches!(detail, Some(crate::Detail { item: crate::DetailViewModel::Artist(artist), .. }) if artist.id == *id),
    );
    let Some(crate::Detail {
        item: crate::DetailViewModel::Artist(artist),
        ..
    }) = detail
    else {
        unreachable!()
    };
    artist
}

/// Two tags, "x" on the first track and "y" on the second, of the four
/// tracks, shown as tracks.
fn two_tags(view: &AppCommandView) -> (tape_core::TagId, tape_core::TagId) {
    let catalog = view.views.catalog.updates.clone();
    catalog_command(view, crate::CatalogCommand::RefreshLibrary);
    catalog_command(view, full_library(GroupBy::Track, false));
    let shown = wait_for(catalog, |shown| track_rows(shown).len() == 4);
    let rows = track_rows(&shown);
    for (name, row) in [("x", &rows[0]), ("y", &rows[1])] {
        dispatch(
            view,
            crate::AppCommand::Tags(crate::TagCommand::CreateTag {
                name: name.to_owned(),
                with: Some(crate::NewTagContent::Track(row.id.clone())),
            }),
        );
    }
    let tags = wait_for(view.views.tags.updates.clone(), |tags| tags.tags.len() == 2);
    (tags.tags[0].id.clone(), tags.tags[1].id.clone())
}

#[test]
fn each_listing_view_remembers_its_sort_across_views_and_restarts() {
    use crate::view_models::{sort_first, track_sort_first};
    use crate::{CatalogCommand, default_album_sort, default_track_sort};
    use tape_core::{AlbumSort, AlbumSortOrder, TrackSort, TrackSortOrder};
    let (dir, app, view) = app_with_two_local_tracks();
    let catalog = view.views.catalog.updates.clone();
    let by_duration = TrackSortOrder::new(TrackSort::Duration, true);
    let by_year = AlbumSortOrder::new(AlbumSort::Year, true);

    catalog_command(&view, CatalogCommand::RefreshLibrary);
    catalog_command(&view, full_library(GroupBy::Track, false));
    wait_for(catalog.clone(), |shown| {
        tracks_sort_and_total(shown) == Some((default_track_sort(), 4))
    });
    sort_tracks(&view, by_duration);
    wait_for(catalog.clone(), |shown| {
        tracks_sort_and_total(shown).is_some_and(|(sort, _)| sort[0] == by_duration)
    });

    catalog_command(&view, full_library(GroupBy::Album, false));
    wait_for(catalog.clone(), |shown| {
        albums_sort(shown) == Some(default_album_sort())
    });
    sort_albums(&view, by_year);
    wait_for(catalog.clone(), |shown| {
        // The year moves up: artist and title stay, and year is not twice.
        albums_sort(shown) == Some(sort_first(by_year, &default_album_sort()))
    });

    catalog_command(&view, full_library(GroupBy::Track, false));
    wait_for(catalog.clone(), |shown| {
        tracks_sort_and_total(shown).is_some_and(|(sort, _)| {
            sort == track_sort_first(by_duration, &default_track_sort())
                && sort[3].sort == TrackSort::TrackNumber
        })
    });

    drop(catalog);
    drop(view);
    drop(app);
    let reopened = open_with_storage(dir.path());
    let StateView::App(view) = reopened.view_state() else {
        panic!("reopening should enter the app directly");
    };
    // The library opens on the listing it last showed, as last sorted.
    let catalog = view.views.catalog.updates.clone();
    wait_for(catalog.clone(), |shown| {
        tracks_sort_and_total(shown).is_some_and(|(sort, _)| sort[0] == by_duration)
    });
    catalog_command(&view, full_library(GroupBy::Album, false));
    wait_for(catalog, |shown| {
        albums_sort(shown).is_some_and(|sort| sort[0] == by_year)
    });
}

#[test]
fn library_grouping_leaves_the_tag_view_and_returning_restores_its_sort() {
    use tape_core::{TrackSort, TrackSortOrder};
    let (_dir, _app, view) = app_with_two_local_tracks();
    let catalog = view.views.catalog.updates.clone();
    let tags = view.views.tags.updates.clone();
    let (tag, _) = two_tags(&view);
    let by_duration = TrackSortOrder::new(TrackSort::Duration, true);
    let select_tag = || catalog_command(&view, tag_view(&view, Some(vec![tag.clone()])));

    catalog_command(&view, full_library(GroupBy::Album, false));
    wait_for(catalog.clone(), |shown| albums_sort(shown).is_some());

    select_tag();
    let tag_tracks = wait_for(catalog.clone(), |shown| tracks_total(shown) == Some(1));
    sort_tracks(&view, by_duration);
    wait_for(catalog.clone(), |shown| {
        tracks_sort_and_total(shown).is_some_and(|(sort, n)| n == 1 && sort[0] == by_duration)
    });

    catalog_command(&view, full_library(GroupBy::Track, false));
    wait_for(catalog.clone(), |shown| tracks_total(shown) == Some(4));
    catalog_command(
        &view,
        crate::CatalogCommand::SortTracks {
            version: tag_tracks.version(),
            first: TrackSortOrder::new(TrackSort::Title, true),
        },
    );
    wait_for(tags, |tags| {
        tags.request == RequestType::FullLibrary(GroupBy::Track)
    });

    select_tag();
    wait_for(catalog, |shown| {
        tracks_sort_and_total(shown).is_some_and(|(sort, n)| n == 1 && sort[0] == by_duration)
    });
}

#[test]
fn each_tag_selection_has_its_own_sort() {
    use crate::{default_track_sort, tag_track_sort};
    use tape_core::{TrackSort, TrackSortOrder};
    let (_dir, _app, view) = app_with_two_local_tracks();
    let catalog = view.views.catalog.updates.clone();
    let by_duration = TrackSortOrder::new(TrackSort::Duration, true);
    let by_title = TrackSortOrder::new(TrackSort::Title, true);

    let (x, y) = two_tags(&view);
    let select = |tag_ids| catalog_command(&view, tag_view(&view, tag_ids));
    let wait_sorted = |total: usize, first: Option<TrackSortOrder>| {
        wait_for(catalog.clone(), |shown| {
            tracks_sort_and_total(shown).is_some_and(|(sort, count)| {
                count == total
                    && match first {
                        Some(first) => sort[0] == first,
                        None => sort == default_track_sort(),
                    }
            })
        });
    };

    wait_sorted(4, None);
    sort_tracks(&view, by_duration);
    wait_sorted(4, Some(by_duration));

    // X was never sorted: its tracks come in the tag's order. Then by title.
    select(Some(vec![x.clone()]));
    wait_for(catalog.clone(), |shown| {
        tracks_sort_and_total(shown) == Some((tag_track_sort(), 1))
    });
    sort_tracks(&view, by_title);
    wait_sorted(1, Some(by_title));

    // Each selection keeps its sort.
    select(None);
    wait_sorted(4, Some(by_duration));
    select(Some(vec![x.clone()]));
    wait_sorted(1, Some(by_title));

    // A combination of tags is its own view.
    select(Some(vec![x, y]));
    wait_sorted(0, None);
}

#[test]
fn a_tag_order_is_only_for_a_selection_of_one_tag() {
    use crate::view_models::track_sort_first;
    use crate::{default_track_sort, tag_track_sort};
    use tape_core::{TrackSort, TrackSortOrder};
    let (_dir, _app, view) = app_with_two_local_tracks();
    let catalog = view.views.catalog.updates.clone();
    let by_tag = TrackSortOrder::new(TrackSort::TagOrder, true);
    let by_title = TrackSortOrder::new(TrackSort::Title, true);
    let (x, y) = two_tags(&view);
    let select = |tag_ids| catalog_command(&view, tag_view(&view, tag_ids));

    // Commands are handled in order: the title comes first, and the tag's
    // order that came before it was dropped.
    for tag_ids in [None, Some(vec![x.clone(), y]), Some(vec![])] {
        let command = tag_view(&view, tag_ids);
        let crate::CatalogCommand::Show(expected) = &command else {
            unreachable!()
        };
        let expected = expected.clone();
        catalog_command(&view, command);
        wait_for(catalog.clone(), |shown| {
            shown
                .listing()
                .is_some_and(|listing| listing.request == expected)
        });
        sort_tracks(&view, by_tag);
        sort_tracks(&view, by_title);
        wait_for(catalog.clone(), |shown| {
            tracks_sort_and_total(shown)
                .is_some_and(|(sort, _)| sort == track_sort_first(by_title, &default_track_sort()))
        });
    }

    // One tag: its tracks come in the tag's order by default, and it can be
    // asked for again after another sort.
    select(Some(vec![x]));
    wait_for(catalog.clone(), |shown| {
        tracks_sort_and_total(shown) == Some((tag_track_sort(), 1))
    });
    sort_tracks(&view, by_title);
    wait_for(catalog.clone(), |shown| {
        tracks_sort_and_total(shown)
            .is_some_and(|(sort, _)| sort == track_sort_first(by_title, &tag_track_sort()))
    });
    sort_tracks(&view, by_tag);
    // The tag's order was already in the sort: it moves up, not twice.
    wait_for(catalog, |shown| {
        tracks_sort_and_total(shown).is_some_and(|(sort, _)| {
            sort == track_sort_first(by_tag, &track_sort_first(by_title, &tag_track_sort()))
        })
    });
}

#[test]
fn moving_tracks_in_a_tag_reorders_its_listing() {
    use crate::TagCommand;
    use tape_core::Placement;
    let (_dir, _app, view) = app_with_two_local_tracks();
    let catalog = view.views.catalog.updates.clone();
    let (x, _) = two_tags(&view);
    let all = track_rows(&wait_for(catalog.clone(), |shown| {
        track_rows(shown).len() == 4
    }));
    catalog_command(&view, tag_view(&view, Some(vec![x.clone()])));
    let first = track_rows(&wait_for(catalog.clone(), |shown| {
        track_rows(shown).len() == 1
    }))[0]
        .id
        .clone();
    // X holds `first`; the other tracks come after it, in this order.
    let others: Vec<_> = all
        .iter()
        .map(|row| row.id.clone())
        .filter(|id| *id != first)
        .collect();
    dispatch(
        &view,
        crate::AppCommand::Tags(TagCommand::AddTracksToTag {
            tag_id: x.clone(),
            track_ids: others.clone(),
        }),
    );
    let order = [&first, &others[0], &others[1], &others[2]];
    let listed = |expected: [&tape_core::TrackId; 4]| {
        wait_for(catalog.clone(), |shown| {
            let rows = track_rows(shown);
            rows.len() == 4 && rows.iter().zip(expected).all(|(row, id)| row.id == *id)
        });
    };
    listed(order);

    let move_tracks = |track_ids: Vec<&tape_core::TrackId>, placement| {
        dispatch(
            &view,
            crate::AppCommand::Tags(TagCommand::MoveTracks {
                tag_id: x.clone(),
                track_ids: track_ids.into_iter().cloned().collect(),
                placement,
            }),
        );
    };
    move_tracks(vec![order[3]], Placement::Before(order[0].clone()));
    listed([order[3], order[0], order[1], order[2]]);
    move_tracks(vec![order[3], order[0]], Placement::After(order[2].clone()));
    listed([order[1], order[2], order[3], order[0]]);
}

#[test]
fn all_the_music_goes_back_to_the_albums_a_library_opened_on() {
    let dir = tempfile::tempdir().unwrap();
    let app = open_with_storage(dir.path());
    let sessions = app.watch_session();
    let StateView::Onboarding(onboarding) = app.view_state() else {
        panic!("a fresh app should start in onboarding mode");
    };
    onboarding
        .commands
        .dispatch(OnboardingCommand::CreateLibrary {
            name: "Music".to_owned(),
        })
        .unwrap();
    wait_for(sessions, |session| session.mode == TapeMode::App);
    let StateView::App(view) = app.view_state() else {
        panic!("creating a library should enter the app");
    };
    let catalog = view.views.catalog.updates.clone();
    wait_for(catalog.clone(), |shown| albums_sort(shown).is_some());

    dispatch(
        &view,
        crate::AppCommand::Tags(crate::TagCommand::CreateTag {
            name: "a".to_owned(),
            with: None,
        }),
    );
    let tags = wait_for(view.views.tags.updates.clone(), |tags| tags.tags.len() == 1);
    let tag = tags.tags[0].id.clone();
    let select = |tag_ids| catalog_command(&view, tag_view(&view, tag_ids));

    select(Some(vec![tag]));
    wait_for(catalog.clone(), |shown| {
        tracks_sort_and_total(shown).is_some()
    });
    select(None);
    wait_for(catalog, |shown| albums_sort(shown).is_some());
}

#[test]
fn deleting_selected_tags_returns_to_all_music_after_the_last_one() {
    let (_dir, _app, view) = app_with_two_local_tracks();
    let catalog = view.views.catalog.updates.clone();
    let (x, y) = two_tags(&view);
    let select = |tag_ids| catalog_command(&view, tag_view(&view, tag_ids));

    catalog_command(&view, full_library(GroupBy::Album, false));
    wait_for(catalog.clone(), |shown| albums_sort(shown).is_some());
    select(Some(vec![x.clone(), y.clone()]));
    wait_for(catalog.clone(), |shown| {
        tracks_sort_and_total(shown).is_some()
    });

    dispatch(
        &view,
        crate::AppCommand::Tags(crate::TagCommand::DeleteTag { tag_id: y }),
    );
    wait_for(catalog.clone(), |shown| tracks_total(shown) == Some(1));
    let tags = wait_for(view.views.tags.updates.clone(), |tags| {
        tags.request.selected_tags() == Some(std::slice::from_ref(&x))
    });
    assert_eq!(tags.tags.len(), 1);

    dispatch(
        &view,
        crate::AppCommand::Tags(crate::TagCommand::DeleteTag { tag_id: x }),
    );
    wait_for(catalog, |shown| albums_sort(shown).is_some());
}

#[test]
fn deleting_the_only_selected_tag_shows_all_the_music_not_untagged() {
    let (_dir, _app, view) = app_with_two_local_tracks();
    let (x, _y) = two_tags(&view);
    let select = |tag_ids| catalog_command(&view, tag_view(&view, tag_ids));

    // An empty selection is the songs without a tag, and stays so.
    select(Some(Vec::new()));
    wait_for(view.views.tags.updates.clone(), |tags| {
        tags.request.selected_tags() == Some(&[])
    });

    select(Some(vec![x.clone()]));
    wait_for(view.views.tags.updates.clone(), |tags| {
        tags.request.selected_tags() == Some(std::slice::from_ref(&x))
    });
    dispatch(
        &view,
        crate::AppCommand::Tags(crate::TagCommand::DeleteTag { tag_id: x }),
    );
    let tags = wait_for(view.views.tags.updates.clone(), |tags| {
        tags.tags.len() == 1 && tags.request.selected_tags().is_none()
    });
    assert_eq!(tags.request.selected_tags(), None);
}

/// Exporting copies each track this device has with the library's current
/// fields under `Artist/Album`, writes each tag as a playlist in its order,
/// reports the tracks whose file is missing, and replaces no file.
#[test]
fn exporting_writes_tagged_copies_and_playlists_without_replacing_files() {
    let dir = tempfile::tempdir().unwrap();
    let importer = Arc::new(TestImporter::default());
    let app = open_with_importer(&dir.path().join("app"), Arc::clone(&importer));
    let view = app_with_library(&app);
    let catalog = library_catalog(&app);
    let rt = &app.inner.runtime;
    let tracks = |app: &TapeApp| {
        app.inner
            .runtime
            .block_on(library_catalog(app).tracks(tape_core::TrackQuery::new()))
            .unwrap()
    };

    // The FLAC, edited after its import.
    let music = music(dir.path(), &["sine.flac"]);
    let lyrics = "Synthetic opening\n\nFinale é";
    let original = music.join("sine.flac");
    let mut tag = lofty::tag::Tag::new(lofty::tag::TagType::VorbisComments);
    tag.insert_text(lofty::tag::ItemKey::Lyrics, lyrics.into());
    lofty::prelude::TagExt::save_to_path(&tag, &original, lofty::config::WriteOptions::default())
        .unwrap();
    let original_bytes = std::fs::read(&original).unwrap();
    import(&view, &music, |import| import.imported == 1);
    let flac = tracks(&app).remove(0);
    let edit = |field, after| crate::TrackEdit {
        track: flac.id.clone(),
        field,
        before: flac.field(field),
        after,
    };
    let result = rt
        .block_on(app.edit_tracks(vec![
            edit(
                crate::TrackField::Title,
                crate::TrackValue::Title("Song/One".into()),
            ),
            edit(
                crate::TrackField::Artists,
                crate::TrackValue::Artists(tape_core::TrackArtists::one("#AC/DC")),
            ),
            edit(
                crate::TrackField::Album,
                crate::TrackValue::Album(Some("Live".into())),
            ),
            edit(
                crate::TrackField::TrackNumber,
                crate::TrackValue::TrackNumber(Some(3)),
            ),
        ]))
        .unwrap();
    assert_eq!(result.written, 4);

    // Two untagged files; one of them then lost.
    for file in ["sine.mp3", "sine.wav"] {
        std::fs::copy(
            Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../media/import-export/tests/fixtures")
                .join(file),
            music.join(file),
        )
        .unwrap();
    }
    import(&view, &music, |import| import.imported == 2);
    let others: Vec<_> = tracks(&app)
        .into_iter()
        .filter(|track| track.id != flac.id)
        .collect();
    let (lost, kept) = (&others[0], &others[1]);
    let state = app.app_state().unwrap();
    let path = rt
        .block_on(state.library.files.locate(lost.blob_id))
        .unwrap()
        .unwrap();
    std::fs::remove_file(path).unwrap();

    // A tag of all three, in an order of its own.
    dispatch(
        &view,
        crate::AppCommand::Tags(crate::TagCommand::CreateTag {
            name: "Road: trip".into(),
            with: None,
        }),
    );
    let tags = wait_for(view.views.tags.updates.clone(), |tags| tags.tags.len() == 1);
    let ids = vec![kept.id.clone(), lost.id.clone(), flac.id.clone()];
    dispatch(
        &view,
        crate::AppCommand::Tags(crate::TagCommand::AddTracksToTag {
            tag_id: tags.tags[0].id.clone(),
            track_ids: ids.clone(),
        }),
    );
    let tagged = tape_core::TrackQuery::new()
        .filter(tape_core::TrackFilter::has_tag(tags.tags[0].id.clone()))
        .sort([tape_core::TrackSort::TagOrder]);
    until_synced("the tag's tracks", || {
        rt.block_on(catalog.track_ids(tagged.clone())).unwrap() == ids
    });

    // A file of the user's where the FLAC's copy goes.
    let out = dir.path().join("export");
    let album = out.join("#AC_DC/Live");
    std::fs::create_dir_all(&album).unwrap();
    std::fs::write(album.join("03 Song_One.flac"), b"mine").unwrap();

    rt.block_on(catalog.create_tag("Empty", test_cover()))
        .unwrap();
    let progress = Arc::new(std::sync::Mutex::new(Vec::new()));
    let observed = Arc::clone(&progress);
    let report = rt
        .block_on(app.export_library(out.clone(), move |current| {
            observed.lock().unwrap().push(current);
        }))
        .unwrap();
    let progress = progress.lock().unwrap();
    let tracks: Vec<_> = progress
        .iter()
        .filter(|current| current.phase == crate::ExportPhase::Tracks)
        .map(|current| (current.processed, current.total))
        .collect();
    assert_eq!(
        tracks,
        [(0, 3), (1, 3), (2, 3), (3, 3)],
        "each copied or missing track advances progress"
    );
    assert_eq!(
        progress.last().unwrap().phase,
        crate::ExportPhase::Playlists
    );
    assert_eq!(progress.last().unwrap().processed, 3);
    drop(progress);

    assert_eq!((report.exported, report.playlists), (2, 2));
    assert_eq!(
        std::fs::read_to_string(out.join("Empty.m3u8")).unwrap(),
        "#EXTM3U\n#PLAYLIST:Empty\n"
    );
    assert_eq!(
        report.missing,
        vec![format!("{} – {}", lost.artists, lost.title)]
    );
    assert!(report.failed.is_empty(), "{:?}", report.failed);
    assert_eq!(
        std::fs::read(album.join("03 Song_One.flac")).unwrap(),
        b"mine"
    );
    let exported = album.join("03 Song_One (2).flac");
    let tagged = lofty::read_from_path(exported).unwrap();
    let tag = lofty::prelude::TaggedFileExt::primary_tag(&tagged).unwrap();
    assert_eq!(tag.get_string(lofty::tag::ItemKey::Lyrics), Some(lyrics));
    assert_eq!(std::fs::read(original).unwrap(), original_bytes);
    // Without an artist, the folder of the unknown artist.
    assert!(kept.artists.is_empty());
    let kept_dir = out.join("Unknown Artist/Unknown Album");
    let kept_file = std::fs::read_dir(&kept_dir)
        .unwrap()
        .next()
        .unwrap()
        .unwrap()
        .file_name();
    let playlist = std::fs::read_to_string(out.join("Road_ trip.m3u8")).unwrap();
    let lines: Vec<_> = playlist
        .lines()
        .filter(|line| !line.starts_with('#'))
        .collect();
    assert_eq!(
        lines,
        vec![
            format!(
                "./Unknown Artist/Unknown Album/{}",
                kept_file.to_string_lossy()
            ),
            "./#AC_DC/Live/03 Song_One (2).flac".to_owned(),
        ]
    );

    // Failed copies also finish their unit of work instead of stalling the bar.
    let failed_out = dir.path().join("failed-export");
    std::fs::create_dir(&failed_out).unwrap();
    std::fs::write(failed_out.join("#AC_DC"), b"occupied").unwrap();
    std::fs::write(failed_out.join("Unknown Artist"), b"occupied").unwrap();
    let progress = Arc::new(std::sync::Mutex::new(Vec::new()));
    let observed = Arc::clone(&progress);
    let report = rt
        .block_on(app.export_library(failed_out, move |current| {
            observed.lock().unwrap().push(current);
        }))
        .unwrap();
    assert_eq!(report.exported, 0);
    assert_eq!(report.failed.len(), 2);
    let progress = progress.lock().unwrap();
    let finished = progress.last().unwrap();
    assert_eq!((finished.processed, finished.total), (3, 3));
    assert_eq!(finished.phase, crate::ExportPhase::Playlists);
}

#[test]
fn exported_artist_photos_round_trip_into_the_matching_artist() {
    use tape_core::{ArtistQuery, TrackQuery};
    let dir = tempfile::tempdir().unwrap();
    let source = open_with_storage(&dir.path().join("source"));
    let source_view = app_with_library(&source);
    let audio = music(dir.path(), &["sine.flac", "sine.mp3"]);
    import(&source_view, &audio, |progress| progress.imported == 2);
    let catalog = library_catalog(&source);
    let artist = source.inner.runtime.block_on(async {
        let tracks = catalog.tracks(TrackQuery::new()).await.unwrap();
        for track in &tracks {
            catalog
                .set_track_field(
                    &track.id,
                    crate::TrackValue::Artists(tape_core::TrackArtists::one("AC/DC")),
                )
                .await
                .unwrap();
        }
        catalog.tracks(TrackQuery::new()).await.unwrap()[0]
            .artist_ids()
            .remove(0)
    });
    for (slot, width) in [
        (crate::ArtistImageSlot::Default, 7),
        (crate::ArtistImageSlot::Banner, 9),
    ] {
        let photo = dir.path().join(format!("photo{width}.png"));
        image::RgbImage::new(width, 5).save(&photo).unwrap();
        source
            .inner
            .runtime
            .block_on(source.set_artist_image(artist.clone(), slot, Some(photo)))
            .unwrap();
    }
    let images_of = |app: &TapeApp, id: tape_core::ArtistId| {
        app.inner.runtime.block_on(async {
            let catalog = library_catalog(app);
            catalog
                .artist_images_by_ids(std::slice::from_ref(&id))
                .await
                .unwrap()
                .remove(&id)
                .unwrap()
        })
    };
    let wanted = images_of(&source, artist.clone());
    assert!(wanted.image.is_some() && wanted.banner.is_some());

    let out = dir.path().join("export");
    std::fs::create_dir(&out).unwrap();
    let report = source
        .inner
        .runtime
        .block_on(source.export_library(out.clone(), |_| {}))
        .unwrap();
    assert_eq!(report.artist_images, 2);
    assert!(out.join("AC_DC/artist.png").is_file());
    assert!(out.join("AC_DC/banner.png").is_file());

    let target = open_with_storage(&dir.path().join("target"));
    let target_view = app_with_library(&target);
    import(&target_view, &out, |progress| {
        progress.imported == 2 && progress.done == progress.total.unwrap() && progress.failed == 0
    });
    let target_artist = target.inner.runtime.block_on(async {
        let artists = library_catalog(&target)
            .artists(ArtistQuery::new())
            .await
            .unwrap();
        artists.into_iter().find(|a| a.name == "AC/DC").unwrap().id
    });
    assert_eq!(images_of(&target, target_artist), wanted);
}

#[test]
fn exported_playlists_round_trip_tag_images_order_empty_tags_and_cached_sources() {
    use tape_core::ops::TagValue;
    use tape_core::{TagQuery, TrackFilter, TrackQuery, TrackSort};
    let description = "Une sélection pour les soirées d’été 🌿";
    let dir = tempfile::tempdir().unwrap();
    let source = open_with_storage(&dir.path().join("source"));
    let source_view = app_with_library(&source);
    let audio = music(dir.path(), &["sine.flac", "sine.mp3", "sine.wav"]);
    import(&source_view, &audio, |progress| progress.imported == 3);
    let artwork = dir.path().join("artwork.png");
    image::RgbImage::new(7, 5).save(&artwork).unwrap();
    let (blob, size) = source
        .inner
        .runtime
        .block_on(source.prepare_image(artwork))
        .unwrap();
    let catalog = library_catalog(&source);
    let ordered_blobs = source.inner.runtime.block_on(async {
        let tracks = catalog.tracks(TrackQuery::new()).await.unwrap();
        let mut ids: Vec<_> = tracks.iter().map(|track| track.id.clone()).collect();
        ids.reverse();
        for track in &tracks {
            catalog
                .set_track_field(
                    &track.id,
                    crate::TrackValue::Artists(tape_core::TrackArtists::one("#Artiste été")),
                )
                .await
                .unwrap();
        }
        let tag = catalog.create_tag("#été 🌿", test_cover()).await.unwrap();
        catalog.add_tag_to_tracks(&tag, &ids).await.unwrap();
        catalog
            .edit_tag_field(&tag, TagValue::Image(tape_core::ops::Cover { blob, size }))
            .await
            .unwrap();
        catalog
            .edit_tag_field(&tag, TagValue::Description(Some(description.into())))
            .await
            .unwrap();
        catalog.create_tag("Empty", test_cover()).await.unwrap();
        let query = TrackQuery::new()
            .filter(TrackFilter::has_tag(tag))
            .sort([TrackSort::TagOrder]);
        catalog
            .tracks(query)
            .await
            .unwrap()
            .into_iter()
            .map(|track| track.blob_id)
            .collect::<Vec<_>>()
    });
    let out = dir.path().join("export");
    std::fs::create_dir(&out).unwrap();
    // Force numbering; the original tag name must come from #PLAYLIST.
    std::fs::write(out.join("#été 🌿.m3u8"), "#EXTM3U\n#PLAYLIST:#été 🌿\n").unwrap();
    let report = source
        .inner
        .runtime
        .block_on(source.export_library(out.clone(), |_| {}))
        .unwrap();
    assert_eq!((report.exported, report.playlists), (3, 2));
    let playlist_path = out.join("#été 🌿 (2).m3u8");
    let text = std::fs::read_to_string(&playlist_path).unwrap();
    assert!(text.contains(&format!("#TAPE-DESCRIPTION:{description}\n")));
    assert!(text.contains("#TAPE-IMAGE:tag_#été 🌿 (2).jpg\n"));
    assert!(report.failed.is_empty(), "{:?}", report.failed);
    let image_path = out.join("tag_#été 🌿 (2).jpg");
    let jpeg = std::fs::read(&image_path).unwrap();
    assert_eq!(
        image::guess_format(&jpeg).unwrap(),
        image::ImageFormat::Jpeg
    );
    let image_blob = BlobId(*blake3::hash(&jpeg).as_bytes());

    let importer = Arc::new(TestImporter::default());
    let target = open_with_importer(&dir.path().join("target"), Arc::clone(&importer));
    let target_view = app_with_library(&target);
    import(&target_view, &out, |progress| {
        progress.imported == 3 && progress.failed == 0
    });
    let assert_tags = |app: &TapeApp, expected: &[BlobId]| {
        app.inner.runtime.block_on(async {
            let catalog = library_catalog(app);
            let tags = catalog.tags(TagQuery::new()).await.unwrap();
            assert_eq!(tags.len(), 2);
            let named = tags.iter().find(|tag| tag.name == "#été 🌿").unwrap();
            assert_eq!(named.description.as_deref(), Some(description));
            assert_eq!(named.image, (image_blob, jpeg.len() as u64));
            let query = TrackQuery::new()
                .filter(TrackFilter::has_tag(named.id.clone()))
                .sort([TrackSort::TagOrder]);
            let blobs = catalog
                .tracks(query)
                .await
                .unwrap()
                .into_iter()
                .map(|track| track.blob_id)
                .collect::<Vec<_>>();
            assert_eq!(blobs, expected);
            let empty = tags.iter().find(|tag| tag.name == "Empty").unwrap();
            assert_eq!(
                catalog
                    .count_tracks(TrackFilter::has_tag(empty.id.clone()))
                    .await
                    .unwrap(),
                0
            );
        })
    };
    assert_tags(&target, &ordered_blobs);
    let prepared = importer.prepared.load(std::sync::atomic::Ordering::Relaxed);
    import(&target_view, &out, |progress| {
        progress.imported == 0 && progress.already_there == 3
    });
    assert_eq!(
        importer.prepared.load(std::sync::atomic::Ordering::Relaxed),
        prepared
    );
    assert_tags(&target, &ordered_blobs);

    // A changed playlist reorders existing members, including three or more.
    // The explicit image reference still works when the playlist is renamed.
    let reordered_path = out.join("Reordered.m3u8");
    std::fs::rename(playlist_path, &reordered_path).unwrap();
    let mut entries = tape_import_export::read_playlist(&reordered_path)
        .unwrap()
        .tracks;
    entries.reverse();
    let text = format!(
        "#EXTM3U\n#PLAYLIST:#été 🌿\n#TAPE-DESCRIPTION:{description}\n#TAPE-IMAGE:tag_#été 🌿 (2).jpg\n{}\n",
        entries
            .iter()
            .map(|path| path.to_string_lossy())
            .collect::<Vec<_>>()
            .join("\n")
    );
    std::fs::write(&reordered_path, text).unwrap();
    import(&target_view, &reordered_path, |progress| {
        progress.paths.first().is_some_and(|p| p == &reordered_path) && progress.already_there == 3
    });
    let mut reversed = ordered_blobs.clone();
    reversed.reverse();
    assert_tags(&target, &reversed);

    // Selecting only the playlist brings in its referenced audio, and empty
    // playlists can be selected independently too.
    let standalone = open_with_storage(&dir.path().join("standalone"));
    let standalone_view = app_with_library(&standalone);
    import(&standalone_view, &reordered_path, |progress| {
        progress.imported == 3
    });
    import(&standalone_view, &out.join("Empty.m3u8"), |progress| {
        progress.imported == 0 && progress.already_there == 0
    });
    assert_tags(&standalone, &reversed);
    let solo = out.join("tag_Solo.jpg");
    std::fs::copy(&image_path, &solo).unwrap();
    import(&standalone_view, &solo, |progress| {
        progress.imported == 0 && progress.done == 1 && progress.failed == 0
    });
    standalone.inner.runtime.block_on(async {
        let tags = library_catalog(&standalone)
            .tags(TagQuery::new())
            .await
            .unwrap();
        let solo = tags.iter().find(|tag| tag.name == "Solo").unwrap();
        assert_eq!(solo.image, (image_blob, jpeg.len() as u64));
    });
    let broken = out.join("Broken.m3u8");
    std::fs::write(
        &broken,
        "#EXTM3U\nmissing.flac\nhttps://example.org/song.mp3\n",
    )
    .unwrap();
    let progress = import(&standalone_view, &broken, |progress| progress.failed == 2);
    assert_eq!(progress.problems.len(), 2);
}

#[test]
fn scoped_and_drag_export_handle_tracks_albums_tags_and_multi_path_import() {
    use tape_core::ops::TagValue;
    use tape_core::{TagQuery, TrackQuery};

    let dir = tempfile::tempdir().unwrap();
    let source = open_with_storage(&dir.path().join("source"));
    let source_view = app_with_library(&source);
    let folder_a = dir.path().join("batch-a");
    let folder_b = dir.path().join("batch-b");
    std::fs::create_dir(&folder_a).unwrap();
    std::fs::create_dir(&folder_b).unwrap();
    let fixtures =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../media/import-export/tests/fixtures");
    std::fs::copy(fixtures.join("sine.flac"), folder_a.join("a.flac")).unwrap();
    std::fs::copy(fixtures.join("sine.mp3"), folder_b.join("b.mp3")).unwrap();

    // Multi-path import ingests separate files/folders in one batch.
    source_view
        .commands
        .dispatch(crate::AppCommand::Imports(
            crate::ImportCommand::ImportPaths(vec![folder_a.join("a.flac"), folder_b]),
        ))
        .unwrap();
    wait_for(source_view.views.status.updates.clone(), |status| {
        status.import.as_ref().is_some_and(|import| {
            import.phase == crate::ImportProgressPhase::Finished && import.imported == 2
        })
    });

    let artwork = dir.path().join("tag-art.png");
    image::RgbImage::new(6, 6).save(&artwork).unwrap();
    let (art_blob, art_size) = source
        .inner
        .runtime
        .block_on(source.prepare_image(artwork))
        .unwrap();

    let (track_ids, album_id, tag_id) = source.inner.runtime.block_on(async {
        let catalog = library_catalog(&source);
        let tracks = catalog.tracks(TrackQuery::new()).await.unwrap();
        let ids: Vec<_> = tracks.iter().map(|t| t.id.clone()).collect();
        for track in &tracks {
            catalog
                .set_track_field(&track.id, crate::TrackValue::Album(Some("Sun".into())))
                .await
                .unwrap();
            catalog
                .set_track_field(
                    &track.id,
                    crate::TrackValue::Artists(tape_core::TrackArtists::one("Sol")),
                )
                .await
                .unwrap();
        }
        let tracks = catalog.tracks(TrackQuery::new()).await.unwrap();
        let album_id = tracks[0].album_id.clone();
        let tag_id = catalog.create_tag("Summer", test_cover()).await.unwrap();
        catalog.add_tag_to_tracks(&tag_id, &ids).await.unwrap();
        catalog
            .edit_tag_field(
                &tag_id,
                TagValue::Image(tape_core::ops::Cover {
                    blob: art_blob,
                    size: art_size,
                }),
            )
            .await
            .unwrap();
        (ids, album_id, tag_id)
    });

    // Drag export of tracks produces flat audio files in the managed scratch dir.
    let track_drag = source
        .inner
        .runtime
        .block_on(source.export_for_drag(crate::ExportScope::Tracks(track_ids.clone())))
        .unwrap();
    assert_eq!(track_drag.exported, 2);
    assert_eq!(track_drag.items.len(), 2);
    assert!(
        track_drag
            .items
            .iter()
            .all(|(p, is_dir)| !*is_dir && p.is_file())
    );
    let first_drag_dir = track_drag.items[0].0.parent().unwrap().to_path_buf();

    // Drag export of an album produces a single album folder.
    let album_drag = source
        .inner
        .runtime
        .block_on(source.export_for_drag(crate::ExportScope::Albums(vec![album_id])))
        .unwrap();
    assert_eq!(album_drag.exported, 2);
    assert_eq!(album_drag.items.len(), 1);
    assert!(album_drag.items[0].1 && album_drag.items[0].0.is_dir());

    // Drag export of a tag produces a folder with tracks, m3u8, and tag image,
    // and prunes the first drag run while keeping the previous run alive.
    let tag_drag = source
        .inner
        .runtime
        .block_on(source.export_for_drag(crate::ExportScope::Tag(tag_id.clone())))
        .unwrap();
    assert!(
        !first_drag_dir.exists(),
        "older drag staging folder should be pruned"
    );
    assert_eq!(
        (tag_drag.exported, tag_drag.playlists, tag_drag.tag_images),
        (2, 1, 1)
    );
    assert_eq!(tag_drag.items.len(), 1);
    let (tag_folder, is_dir) = &tag_drag.items[0];
    assert!(*is_dir);
    assert!(tag_folder.join("Summer.m3u8").is_file());
    assert!(tag_folder.join("tag_Summer.jpg").is_file());

    // Scoped right-click export of a tag writes the same self-contained folder.
    let dest = dir.path().join("chosen-dest");
    std::fs::create_dir(&dest).unwrap();
    let scoped = source
        .inner
        .runtime
        .block_on(source.export_scope(crate::ExportScope::Tag(tag_id), dest.clone(), |_| {}))
        .unwrap();
    assert_eq!(
        (scoped.exported, scoped.playlists, scoped.tag_images),
        (2, 1, 1)
    );
    assert!(dest.join("Summer/Summer.m3u8").is_file());
    assert!(dest.join("Summer/tag_Summer.jpg").is_file());

    // Re-importing the dragged tag folder restores tracks, tag, and tag image.
    let target = open_with_storage(&dir.path().join("target"));
    let target_view = app_with_library(&target);
    import(&target_view, tag_folder, |progress| {
        progress.imported == 2 && progress.tag_images_imported == 1 && progress.failed == 0
    });
    target.inner.runtime.block_on(async {
        let catalog = library_catalog(&target);
        let tags = catalog.tags(TagQuery::new()).await.unwrap();
        assert_eq!(tags.len(), 1);
        assert_eq!(tags[0].display_name, "Summer");
    });
}

// Automatic downloads (ADR 0005).

/// The laptop has three tracks with real files ("Track 1" to "Track 3") and
/// the tag "Mix" on the first; the phone joined and knows them all, with the
/// automatic downloads' margin at nothing (a test disk may be small).
struct Mixed {
    _dirs: (TempDir, TempDir),
    laptop: TapeApp,
    phone: TapeApp,
    laptop_view: AppCommandView,
    phone_view: AppCommandView,
    tag: tape_core::TagId,
    tracks: Vec<tape_core::TrackId>,
    blobs: Vec<tape_core::ops::BlobId>,
}

const SONG_BYTES: u64 = 3000;

fn mixed_library() -> Mixed {
    let dirs = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let laptop = open_networked(dirs.0.path(), "Laptop");
    let phone = open_networked(dirs.1.path(), "Phone");
    let laptop_view = app_with_library(&laptop);
    let mut blobs = Vec::new();
    let mut new_tracks = Vec::new();
    for seed in 1..=3u8 {
        let song: Vec<u8> = (0..SONG_BYTES as u32)
            .map(|i| (i * 7 + u32::from(seed)) as u8)
            .collect();
        let blob = real_file(&laptop, &song, false);
        new_tracks.push(tape_core::ops::NewTrack {
            blob,
            size: SONG_BYTES,
            ..plain_track(seed)
        });
        blobs.push(blob);
    }
    let catalog = open_library(&laptop).catalog;
    let (tag, tracks) = laptop.inner.runtime.block_on(async {
        let tracks = catalog.register_tracks(new_tracks).await.unwrap();
        catalog
            .record_arrivals(Vec::new(), blobs.clone())
            .await
            .unwrap();
        let tag = catalog.create_tag("Mix", test_cover()).await.unwrap();
        catalog.add_tag_to_tracks(&tag, &tracks[..1]).await.unwrap();
        (tag, tracks)
    });
    let phone_view = invite_and_join(&laptop, &laptop_view, &phone);
    let phone_catalog = library_catalog(&phone);
    until_synced("the library on the phone", || {
        phone
            .inner
            .runtime
            .block_on(phone_catalog.tracks(tape_core::TrackQuery::new()))
            .unwrap()
            .len()
            == 3
    });
    set_margin(&phone_view, 0);
    Mixed {
        _dirs: dirs,
        laptop,
        phone,
        laptop_view,
        phone_view,
        tag,
        tracks,
        blobs,
    }
}

fn set_margin(view: &AppCommandView, bytes: u64) {
    dispatch(
        view,
        crate::AppCommand::UpdateDeviceSettings(DeviceSettingsChange::SetAutoDownloadMargin(bytes)),
    );
}

fn keep_tag(view: &AppCommandView, tag: &tape_core::TagId, keep: bool) {
    dispatch(
        view,
        crate::AppCommand::Files(crate::FileCommand::SetAutoDownloadTag {
            tag: tag.clone(),
            keep,
        }),
    );
}

fn keep_library(view: &AppCommandView, keep: bool) {
    dispatch(
        view,
        crate::AppCommand::Files(crate::FileCommand::SetAutoDownloadLibrary { keep }),
    );
}

fn wait_for_kept_library(view: &AppCommandView, keep: bool) {
    wait_for(view.views.settings.updates.clone(), |settings| {
        (settings
            .auto_downloads
            .get(&view.views.library_info.view.library_id)
            == Some(&crate::AutoDownload::All))
            == keep
    });
}

fn tag_is_kept(
    view: &AppCommandView,
    settings: &crate::DeviceSettings,
    tag: &tape_core::TagId,
) -> bool {
    settings
        .auto_downloads
        .get(&view.views.library_info.view.library_id)
        .is_some_and(|choice| choice.keeps_tag(tag))
}

fn wait_for_kept_tag(view: &AppCommandView, tag: &tape_core::TagId, keep: bool) {
    wait_for(view.views.settings.updates.clone(), |settings| {
        tag_is_kept(view, settings, tag) == keep
    });
}

impl Mixed {
    /// The tracks carrying the tag, as the phone knows them.
    fn phone_tagged(&self) -> usize {
        let query = tape_core::TrackQuery {
            filter: tape_core::TrackFilter::has_tag(self.tag.clone()),
            ..tape_core::TrackQuery::new()
        };
        self.phone
            .inner
            .runtime
            .block_on(library_catalog(&self.phone).tracks(query))
            .unwrap()
            .len()
    }

    fn laptop_tags(&self, track: usize) {
        let catalog = library_catalog(&self.laptop);
        self.laptop
            .inner
            .runtime
            .block_on(catalog.add_tag_to_tracks(&self.tag, &self.tracks[track..=track]))
            .unwrap();
    }

    /// Whether the phone has the file of track `index` (from 0).
    fn phone_has(&self, index: usize) -> bool {
        has_file(&self.phone, self.blobs[index])
    }
}

#[test]
fn tagged_tracks_are_downloaded_by_themselves_and_the_others_are_not() {
    let mixed = mixed_library();
    keep_tag(&mixed.phone_view, &mixed.tag, true);
    wait_for_kept_tag(&mixed.phone_view, &mixed.tag, true);
    until_synced("the tagged track's file", || mixed.phone_has(0));
    assert_eq!(
        std::fs::read(file_row(&mixed.phone, mixed.blobs[0]).unwrap().path).unwrap(),
        std::fs::read(file_row(&mixed.laptop, mixed.blobs[0]).unwrap().path).unwrap()
    );
    std::thread::sleep(Duration::from_millis(700));
    assert!(!mixed.phone_has(1) && !mixed.phone_has(2));
    assert_eq!(
        mixed
            .phone_view
            .views
            .downloads
            .updates
            .borrow()
            .auto_download_stopped,
        None
    );
}

#[test]
fn keeping_the_whole_library_downloads_every_track_with_the_same_margin() {
    let mixed = mixed_library();
    set_margin(&mixed.phone_view, u64::MAX);
    keep_library(&mixed.phone_view, true);
    wait_for_kept_library(&mixed.phone_view, true);
    wait_for(mixed.phone_view.views.downloads.updates.clone(), |view| {
        view.auto_download_stopped == Some(3 * SONG_BYTES)
    });
    assert!((0..3).all(|index| !mixed.phone_has(index)));
    assert!(
        !mixed
            .laptop_view
            .views
            .settings
            .updates
            .borrow()
            .auto_downloads
            .contains_key(&mixed.laptop_view.views.library_info.view.library_id)
    );

    set_margin(&mixed.phone_view, 0);
    until_synced("all three audio files, including untagged tracks", || {
        (0..3).all(|index| mixed.phone_has(index))
    });
    let plan = || {
        mixed
            .phone
            .inner
            .runtime
            .block_on(mixed.phone.plan_removal(crate::DownloadScope::Library))
            .unwrap()
    };
    until_synced("the local audio reports", || {
        let plan = plan();
        (plan.tracks, plan.auto_kept) == (0, 3)
    });
    dispatch(
        &mixed.phone_view,
        crate::AppCommand::Files(crate::FileCommand::DeleteFiles(
            crate::DownloadScope::Library,
        )),
    );
    wait_for(mixed.phone_view.views.downloads.updates.clone(), |view| {
        view.message
            .as_deref()
            .is_some_and(|message| message.contains("Kept 3: automatic downloads keep them."))
    });
    assert!((0..3).all(|index| mixed.phone_has(index)));

    // While the whole library is kept, a tag adds nothing to keep.
    keep_tag(&mixed.phone_view, &mixed.tag, true);
    keep_library(&mixed.phone_view, false);
    wait_for_kept_library(&mixed.phone_view, false);
    assert!(
        mixed
            .phone_view
            .views
            .settings
            .updates
            .borrow()
            .auto_downloads
            .is_empty()
    );
    keep_tag(&mixed.phone_view, &mixed.tag, true);
    wait_for_kept_tag(&mixed.phone_view, &mixed.tag, true);
    let plan = plan();
    assert_eq!((plan.tracks, plan.auto_kept), (2, 1));
    assert!((0..3).all(|index| mixed.phone_has(index)));
}

#[test]
fn a_track_tagged_later_on_another_device_is_downloaded_at_the_next_run() {
    let mixed = mixed_library();
    keep_tag(&mixed.phone_view, &mixed.tag, true);
    until_synced("the first file", || mixed.phone_has(0));

    mixed.laptop_tags(1);
    until_synced("the track tagged later", || mixed.phone_has(1));
    std::thread::sleep(Duration::from_millis(700));
    assert!(!mixed.phone_has(2));
}

#[test]
fn untagging_or_turning_a_tag_off_removes_nothing_and_adds_nothing() {
    let mixed = mixed_library();
    keep_tag(&mixed.phone_view, &mixed.tag, true);
    until_synced("the first file", || mixed.phone_has(0));

    // Untagged on the laptop: the phone keeps the file.
    let catalog = library_catalog(&mixed.laptop);
    mixed
        .laptop
        .inner
        .runtime
        .block_on(
            catalog.remove_tag_from_tracks(&mixed.tag, std::slice::from_ref(&mixed.tracks[0])),
        )
        .unwrap();
    until_synced("the untagging on the phone", || mixed.phone_tagged() == 0);
    // The tag turned off: files stay, and a track tagged now is not fetched.
    keep_tag(&mixed.phone_view, &mixed.tag, false);
    wait_for_kept_tag(&mixed.phone_view, &mixed.tag, false);
    mixed.laptop_tags(2);
    until_synced("the tagging on the phone", || mixed.phone_tagged() == 1);
    std::thread::sleep(Duration::from_millis(1200));
    assert!(mixed.phone_has(0));
    assert!(!mixed.phone_has(1) && !mixed.phone_has(2));
    // The choice is the device's: the laptop has none.
    assert!(!tag_is_kept(
        &mixed.laptop_view,
        &mixed.laptop_view.views.settings.updates.borrow(),
        &mixed.tag
    ));
}

#[test]
fn automatic_downloads_stop_at_the_margin_and_resume_when_space_allows() {
    let mixed = mixed_library();
    set_margin(&mixed.phone_view, u64::MAX);
    keep_tag(&mixed.phone_view, &mixed.tag, true);
    let downloads = wait_for(mixed.phone_view.views.downloads.updates.clone(), |view| {
        view.auto_download_stopped.is_some()
    });
    assert_eq!(downloads.auto_download_stopped, Some(SONG_BYTES));
    std::thread::sleep(Duration::from_millis(700));
    assert!(!mixed.phone_has(0));
    assert_eq!(downloaded(&mixed.phone).0, 0);

    // Room again: the next run brings the file and clears the state.
    set_margin(&mixed.phone_view, 0);
    until_synced("the file once there is room", || mixed.phone_has(0));
    wait_for(mixed.phone_view.views.downloads.updates.clone(), |view| {
        view.auto_download_stopped.is_none()
    });
}

#[test]
fn leaving_with_an_automatic_run_pending_keeps_the_device_queue_empty() {
    use tape_network::Network;

    let mixed = mixed_library();
    let laptop = mixed.laptop.device();
    let lan = &laptop.network.as_ref().unwrap().lan;
    // Hold ticket replies so the manual request stays queued, and hold the
    // final sync so a run woken by cancellation has time to try queuing again.
    let _tickets = lan.listen(tape_transfer::tickets::PROTOCOL);
    let _sync = lan.listen(tape_replication::PROTOCOL);
    let phone = mixed.phone.device();
    let queue = phone.network.as_ref().unwrap().downloads.state();
    dispatch(
        &mixed.phone_view,
        crate::AppCommand::Files(crate::FileCommand::Download(crate::DownloadScope::Track(
            mixed.tracks[1].clone(),
        ))),
    );
    wait_for(queue.clone(), |queue| queue.remaining == 1);
    keep_tag(&mixed.phone_view, &mixed.tag, true);
    wait_for_kept_tag(&mixed.phone_view, &mixed.tag, true);
    keep_library(&mixed.phone_view, true);
    wait_for_kept_library(&mixed.phone_view, true);
    let crate::tape::TapeState::App(state) = mixed.phone.inner.state.current() else {
        panic!("expected the app");
    };
    leave(&mixed.phone, &mixed.phone_view);
    assert!(queue.borrow().is_idle());
    assert!(!mixed.phone_has(0));

    // Edits from the old files worker must not recreate the settings.
    mixed.phone.inner.runtime.block_on(async {
        crate::files::auto_download::set_tag(&state, &mixed.tag, true)
            .await
            .unwrap();
        crate::files::auto_download::set_library(&state, true)
            .await
            .unwrap();
        let settings = phone.store.device_settings().await;
        assert!(
            !settings
                .auto_downloads
                .contains_key(&state.library.info.library_id)
        );
    });
}

#[test]
fn turning_off_a_tag_waits_for_an_in_flight_run_and_clears_its_warning() {
    let mixed = mixed_library();
    set_margin(&mixed.phone_view, u64::MAX);
    keep_tag(&mixed.phone_view, &mixed.tag, true);
    wait_for(mixed.phone_view.views.downloads.updates.clone(), |view| {
        view.auto_download_stopped == Some(SONG_BYTES)
    });
    let crate::tape::TapeState::App(state) = mixed.phone.inner.state.current() else {
        panic!("expected the app");
    };
    let runtime = &mixed.phone.inner.runtime;
    let run = runtime.block_on(state.auto_download.preferences.lock());
    runtime.block_on(async {
        let edit = crate::files::auto_download::set_tag(&state, &mixed.tag, false);
        tokio::pin!(edit);
        assert!(
            std::future::poll_fn(|cx| {
                use std::future::Future;
                std::task::Poll::Ready(edit.as_mut().poll(cx).is_pending())
            })
            .await
        );
        drop(run);
        edit.await.unwrap();
    });
    let downloads = mixed.phone_view.views.downloads.updates.borrow();
    assert!(!tag_is_kept(
        &mixed.phone_view,
        &mixed.phone_view.views.settings.updates.borrow(),
        &mixed.tag
    ));
    assert_eq!(downloads.auto_download_stopped, None);
}

#[tokio::test]
async fn automatic_downloads_do_not_touch_a_queue_that_is_not_empty() {
    use tape_transfer::{DownloadState, NO_SPACE};
    let (state, mut queue) = watch::channel(DownloadState {
        remaining: 3,
        remaining_bytes: 30,
        paused: Some(NO_SPACE.to_owned()),
        ..DownloadState::default()
    });
    let waiting = tokio::time::timeout(
        Duration::from_millis(200),
        crate::files::auto_download::when_quiet(&mut queue),
    )
    .await;
    assert!(waiting.is_err(), "a paused queue is not quiet");
    // The queue ends (the user cancelled it): the run goes on.
    state.send_replace(DownloadState::default());
    tokio::time::timeout(
        Duration::from_secs(5),
        crate::files::auto_download::when_quiet(&mut queue),
    )
    .await
    .expect("an empty queue is quiet");
}

#[test]
fn the_removal_plan_counts_the_tracks_an_automatic_download_keeps() {
    let dir = tempfile::tempdir().unwrap();
    let app = open_with_storage(dir.path());
    let view = app_with_library(&app);
    let (a, _) = two_albums(&app, &view);
    let library = open_library(&app);
    let tag = app.inner.runtime.block_on(async {
        let tag = library
            .catalog
            .create_tag("Mix", test_cover())
            .await
            .unwrap();
        let tracks = library
            .catalog
            .tracks(tape_core::TrackQuery::new())
            .await
            .unwrap();
        // "Track 1", in album A, and "Track 3", in album B.
        let by_title = |title: &str| {
            tracks
                .iter()
                .find(|track| track.title == title)
                .unwrap()
                .id
                .clone()
        };
        let both = [by_title("Track 1"), by_title("Track 3")];
        library
            .catalog
            .add_tag_to_tracks(&tag, &both)
            .await
            .unwrap();
        tag
    });
    let plan =
        |scope: crate::DownloadScope| app.inner.runtime.block_on(app.plan_removal(scope)).unwrap();
    let album = || crate::DownloadScope::Albums(vec![a.clone()]);
    assert_eq!(plan(album()).auto_kept, 0);

    keep_tag(&view, &tag, true);
    wait_for_kept_tag(&view, &tag, true);
    // Of the album's two local tracks, one is kept; of the library's three, two.
    let kept = plan(album());
    assert_eq!(
        (kept.tracks, kept.bytes, kept.last_copies, kept.auto_kept),
        (1, 10, 1, 1)
    );
    assert_eq!(plan(crate::DownloadScope::Library).auto_kept, 2);

    // Not kept any more once the tag is off.
    keep_tag(&view, &tag, false);
    wait_for_kept_tag(&view, &tag, false);
    assert_eq!(plan(album()).auto_kept, 0);
}

#[test]
fn removing_an_albums_files_keeps_its_tagged_audio() {
    let dir = tempfile::tempdir().unwrap();
    let app = open_with_storage(dir.path());
    let view = app_with_library(&app);
    let (album, _) = two_albums(&app, &view);
    let catalog = library_catalog(&app);
    let tag = app.inner.runtime.block_on(async {
        let tagged = catalog
            .tracks(
                tape_core::TrackQuery::new().filter(tape_core::TrackFilter::album(album.clone())),
            )
            .await
            .unwrap()
            .into_iter()
            .find(|track| track.blob_id == blob_text(1))
            .unwrap();
        let tag = catalog.create_tag("Keep", test_cover()).await.unwrap();
        catalog.add_tag_to_tracks(&tag, &[tagged.id]).await.unwrap();
        tag
    });
    // The command uses the tag setting at deletion time.
    let scope = crate::DownloadScope::Albums(vec![album]);
    let plan = app
        .inner
        .runtime
        .block_on(app.plan_removal(scope.clone()))
        .unwrap();
    assert_eq!((plan.tracks, plan.last_copies), (2, 2));
    keep_tag(&view, &tag, true);
    wait_for_kept_tag(&view, &tag, true);

    dispatch(
        &view,
        crate::AppCommand::Files(crate::FileCommand::DeleteFiles(scope)),
    );
    let message = deletion_message(&view);
    assert!(
        message.starts_with("Deleted 1 downloaded files")
            && message.ends_with("Kept 1: automatic downloads keep them."),
        "{message}"
    );
    let own = catalog.device_id();
    let paths = app.inner.services.library_storage.as_ref();
    assert!(paths.audio_path(&blob_text(1), None).exists() && has_row(&app, 1));
    assert_eq!(holders(&app, &blob_text(1)), [own]);
    assert!(!paths.audio_path(&blob_text(2), None).exists() && !has_row(&app, 2));
    assert!(holders(&app, &blob_text(2)).is_empty());
    assert!(paths.audio_path(&blob_text(3), None).exists() && has_row(&app, 3));
}

#[test]
fn fast_automatic_download_tag_edits_preserve_both_choices() {
    let dir = tempfile::tempdir().unwrap();
    let app = open_with_storage(dir.path());
    let view = app_with_library(&app);
    let catalog = library_catalog(&app);
    let (first, second) = app.inner.runtime.block_on(async {
        (
            catalog.create_tag("First", test_cover()).await.unwrap(),
            catalog.create_tag("Second", test_cover()).await.unwrap(),
        )
    });
    keep_tag(&view, &first, true);
    keep_tag(&view, &second, true);
    wait_for_kept_tag(&view, &second, true);
    assert!(tag_is_kept(
        &view,
        &view.views.settings.updates.borrow(),
        &first
    ));
}

#[test]
fn removal_counts_untagged_tracks_sharing_audio_with_tagged_tracks() {
    let dir = tempfile::tempdir().unwrap();
    let app = open_with_storage(dir.path());
    let view = app_with_library(&app);
    let catalog = library_catalog(&app);
    let path = put(&app, 1, present(), false);
    let (tag, untagged) = app.inner.runtime.block_on(async {
        let tagged = plain_track(1);
        let untagged = tape_core::ops::NewTrack {
            blob: tagged.blob,
            ..plain_track(2)
        };
        let blob = tagged.blob;
        let tracks = catalog
            .register_tracks(vec![tagged, untagged])
            .await
            .unwrap();
        let tag = catalog.create_tag("Keep", test_cover()).await.unwrap();
        catalog.add_tag_to_tracks(&tag, &tracks[..1]).await.unwrap();
        catalog
            .record_arrivals(Vec::new(), vec![blob])
            .await
            .unwrap();
        assert_ne!(tracks[0], tracks[1]);
        (tag, tracks[1].clone())
    });
    keep_tag(&view, &tag, true);
    wait_for_kept_tag(&view, &tag, true);
    let scope = crate::DownloadScope::Track(untagged);
    let plan = app
        .inner
        .runtime
        .block_on(app.plan_removal(scope.clone()))
        .unwrap();
    assert_eq!((plan.tracks, plan.last_copies, plan.auto_kept), (0, 0, 1));
    dispatch(
        &view,
        crate::AppCommand::Files(crate::FileCommand::DeleteFiles(scope)),
    );
    until("the automatic downloads reason", || {
        last_error(&view).is_some_and(|error| {
            error.contains("Automatic downloads keep this track on this device")
        })
    });
    assert!(path.exists() && has_row(&app, 1));
}

#[test]
fn stale_state_versions_drop_play_seek_and_tracklist_edits_without_side_effects() {
    let dir = tempfile::tempdir().unwrap();
    let (_app, view, players) = app_with_players(dir.path());
    let all = rows(&view);
    let op = |row: &crate::TrackRowViewModel| tape_core::ops::TrackId::try_from(&row.id).unwrap();

    // 1. Stale CatalogVersion drops Play.
    let stale_catalog = catalog_version(&view);
    catalog_command(&view, full_library(GroupBy::Artist, false));
    wait_for(view.views.catalog.updates.clone(), |catalog| {
        matches!(catalog, crate::CatalogViewModel::Artists(_))
    });
    dispatch(
        &view,
        crate::AppCommand::Playback(crate::PlaybackCommand::Play {
            version: stale_catalog,
            order: crate::Order::Canonic,
        }),
    );
    std::thread::sleep(Duration::from_millis(150));
    assert_eq!(players.made(), 0);

    // 2. Stale TracklistVersion drops edits and does NOT cancel a pending replacement prompt.
    catalog_command(&view, full_library(GroupBy::Track, false));
    wait_for(view.views.catalog.updates.clone(), |catalog| {
        matches!(catalog, crate::CatalogViewModel::Tracks(_))
    });
    let (_, expected) = play_with_a_queue(&view, &players);
    let stale_tracklist = tracklist_version(&view);
    // Queue one more track so tracklist version advances, then open a replacement prompt.
    dispatch(
        &view,
        crate::AppCommand::Playback(crate::PlaybackCommand::AddToQueue(
            crate::QueueSource::Track(all[0].id.clone()),
        )),
    );
    let after_add = wait_for(view.views.tracklist.updates.clone(), |t| t.queue_len == 4);
    assert_ne!(after_add.version, stale_tracklist);
    play(&view, &all[1]);
    let pending = wait_for(view.views.tracklist.updates.clone(), |t| {
        t.replacement.is_some()
    });
    dispatch(
        &view,
        crate::AppCommand::Playback(crate::PlaybackCommand::RemoveTracklistEntry {
            version: stale_tracklist,
            position: 1,
        }),
    );
    std::thread::sleep(Duration::from_millis(150));
    let still_pending = view.views.tracklist.updates.borrow().clone();
    assert_eq!(still_pending.queue_len, 4);
    assert_eq!(still_pending.replacement, pending.replacement);
    assert_eq!(queued_ids(&view)[0], expected[0]);

    // 3. Stale PlayerVersion drops Seek after advancing to the next track.
    let first_player = wait_for(view.views.player.updates.clone(), Option::is_some).unwrap();
    dispatch(
        &view,
        crate::AppCommand::Playback(crate::PlaybackCommand::Skip),
    );
    let next_player = wait_for(view.views.player.updates.clone(), |p| {
        p.as_ref()
            .is_some_and(|p| p.version != first_player.version)
    })
    .unwrap();
    let sim = players.handle(0);
    until("skipped track playing", || {
        sim.current() == Some(op(&all[1]))
    });
    dispatch(
        &view,
        crate::AppCommand::Playback(crate::PlaybackCommand::Seek {
            version: first_player.version,
            position_ms: 800,
        }),
    );
    std::thread::sleep(Duration::from_millis(150));
    assert_ne!(sim.position_ms(), 800);
    dispatch(
        &view,
        crate::AppCommand::Playback(crate::PlaybackCommand::Seek {
            version: next_player.version,
            position_ms: 450,
        }),
    );
    until("fresh seek applied", || sim.position_ms() == 450);
}

/// "Cancel all" with automatic downloads on warns that they will queue
/// their tracks again; new choices clear the warning.
#[test]
fn cancelling_all_warns_while_automatic_downloads_are_on() {
    let dir = tempfile::tempdir().unwrap();
    let app = open_with_storage(dir.path());
    let view = app_with_library(&app);
    let downloads = view.views.downloads.updates.clone();
    let files = |command| {
        view.commands
            .dispatch(crate::AppCommand::Files(command))
            .unwrap();
    };

    files(crate::FileCommand::SetAutoDownloadLibrary { keep: true });
    wait_for_kept_library(&view, true);
    files(crate::FileCommand::CancelAllDownloads);
    wait_for(downloads.clone(), |view| {
        view.warning
            .as_deref()
            .is_some_and(|text| text.starts_with("Automatic downloads are still on"))
    });

    files(crate::FileCommand::SetAutoDownloadLibrary { keep: false });
    wait_for_kept_library(&view, false);
    wait_for(downloads.clone(), |view| view.warning.is_none());
    // Off: nothing to warn about.
    files(crate::FileCommand::CancelAllDownloads);
    std::thread::sleep(Duration::from_millis(200));
    assert_eq!(downloads.borrow().warning, None);
}

/// docs/decisions/0007-playback.md, "Volume normalization": the loudness
/// measured in the background reaches the catalog, and quiet audio is not boosted.
#[test]
fn an_imported_tracks_loudness_is_measured_and_never_boosted() {
    let dir = tempfile::tempdir().unwrap();
    let music = music(dir.path(), SIMPLE);
    let app = open_with_storage(&dir.path().join("app"));
    let view = app_with_library(&app);
    import(&view, &music, |import| import.imported == 2);
    view.commands
        .dispatch(crate::AppCommand::Catalog(
            crate::CatalogCommand::RefreshLibrary,
        ))
        .unwrap();
    let catalog = wait_for(view.views.catalog.updates.clone(), |catalog| {
        track_rows(catalog).len() == 2
    });
    let row = track_rows(&catalog).remove(0);
    let source = library_tracks(&app);

    // The sines carry no gain tag: the measuring task decodes them once the
    // import ends, and shows its progress in the status.
    let ids: Vec<_> = track_rows(&catalog).into_iter().map(|row| row.id).collect();
    let catalog = &source.library.catalog;
    let measured = |index: usize| {
        app.inner
            .runtime
            .block_on(catalog.playback_loudness(&ids[index]))
            .unwrap()
    };
    let mut waited = 0;
    while (measured(0).is_none() || measured(1).is_none()) && waited < 100 {
        std::thread::sleep(Duration::from_millis(100));
        waited += 1;
    }
    let loudness = measured(0).expect("a sine is measured");
    assert!((-24.0..-20.0).contains(&loudness.lufs()), "{loudness:?}");
    assert_eq!(
        app.inner
            .runtime
            .block_on(catalog.count_tracks_to_measure())
            .unwrap(),
        0
    );
    wait_for(view.views.status.updates.clone(), |status| {
        status.measuring.is_none()
    });
    let item = app.inner.runtime.block_on(source.item(track_id(&row.id)));
    assert_eq!(item.unwrap().gain, 1.0);
}

#[test]
fn tracklist_remaining_count_excludes_current_and_history() {
    let view = |total_count, head, queue_len| crate::TracklistViewModel {
        total_count,
        head,
        queue_len,
        ..crate::TracklistViewModel::default()
    };

    assert_eq!(view(0, None, 0).remaining_count(), 0);
    assert_eq!(view(1, Some(0), 0).remaining_count(), 0);
    assert_eq!(view(5, Some(0), 0).remaining_count(), 4);
    assert_eq!(view(5, Some(2), 0).remaining_count(), 2);
    assert_eq!(view(7, Some(2), 2).remaining_count(), 4);
    assert_eq!(view(5, Some(4), 0).remaining_count(), 0);
    assert_eq!(view(5, Some(10), 0).remaining_count(), 0);
    assert_eq!(view(3, None, 0).remaining_count(), 3);
}

#[test]
fn track_lyrics_from_stored_handles_all_forms_and_ignores_blank_entries() {
    assert_eq!(crate::TrackLyrics::from_stored(None, None), None);
    assert_eq!(
        crate::TrackLyrics::from_stored(Some("  \r\n\t ".into()), None),
        None
    );

    let blank_timed = crate::TimedLyrics {
        unit: crate::LyricTimeUnit::Milliseconds,
        cues: vec![crate::LyricCue {
            timestamp: 0,
            text: "   ".into(),
        }],
    };
    assert_eq!(
        crate::TrackLyrics::from_stored(None, Some(blank_timed)),
        None
    );

    let plain_only = crate::TrackLyrics::from_stored(Some("Line 1".into()), None).unwrap();
    assert_eq!(plain_only.plain.as_deref(), Some("Line 1"));
    assert_eq!(plain_only.timed, None);

    let timed_ms = crate::TimedLyrics {
        unit: crate::LyricTimeUnit::Milliseconds,
        cues: vec![crate::LyricCue {
            timestamp: 500,
            text: "Hello".into(),
        }],
    };
    let both =
        crate::TrackLyrics::from_stored(Some("Plain".into()), Some(timed_ms.clone())).unwrap();
    assert_eq!(both.plain.as_deref(), Some("Plain"));
    assert_eq!(both.timed, Some(timed_ms));

    let timed_frames = crate::TimedLyrics {
        unit: crate::LyricTimeUnit::MpegFrames,
        cues: vec![crate::LyricCue {
            timestamp: 42,
            text: "Frame cue".into(),
        }],
    };
    let frames_only =
        crate::TrackLyrics::from_stored(Some("   ".into()), Some(timed_frames.clone())).unwrap();
    assert_eq!(frames_only.plain, None);
    assert_eq!(frames_only.timed, Some(timed_frames));
}

#[test]
fn player_view_tracks_lyrics_and_remaining_count_across_track_changes() {
    use lofty::TextEncoding;
    use lofty::config::WriteOptions;
    use lofty::id3::v2::{
        BinaryFrame, Frame, Id3v2Tag, SyncTextContentType, SynchronizedTextFrame, TimestampFormat,
        UnsynchronizedTextFrame,
    };
    use lofty::prelude::{Accessor, TagExt};

    let dir = tempfile::tempdir().unwrap();
    let fixtures =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../media/import-export/tests/fixtures");
    let audio_dir = dir.path().join("music");
    std::fs::create_dir_all(&audio_dir).unwrap();
    let options = WriteOptions::default();

    let insert_sylt = |tag: &mut Id3v2Tag, format: TimestampFormat, cues: Vec<(u32, String)>| {
        let frame = SynchronizedTextFrame::new(
            TextEncoding::UTF8,
            *b"eng",
            format,
            SyncTextContentType::Lyrics,
            None,
            cues,
        );
        let bytes = frame.as_bytes(options).unwrap();
        tag.insert(Frame::Binary(BinaryFrame::new(
            frame.id().into_owned(),
            bytes,
        )));
    };

    // Track 1: WAV with both plain USLT and millisecond SYLT lyrics.
    let track1_path = audio_dir.join("01_both.wav");
    std::fs::copy(fixtures.join("sine.wav"), &track1_path).unwrap();
    {
        let mut tag = Id3v2Tag::default();
        tag.set_artist("Artist A".into());
        tag.set_title("01 Both".into());
        tag.insert(Frame::UnsynchronizedText(UnsynchronizedTextFrame::new(
            TextEncoding::UTF8,
            *b"eng",
            String::new(),
            "Plain verse 1",
        )));
        insert_sylt(
            &mut tag,
            TimestampFormat::MS,
            vec![(1_000, "Synced line 1".into())],
        );
        tag.save_to_path(&track1_path, options).unwrap();
    }

    // Track 2: FLAC with no lyrics.
    let track2_path = audio_dir.join("02_none.flac");
    std::fs::copy(fixtures.join("sine.flac"), &track2_path).unwrap();
    {
        let mut tagged = lofty::read_from_path(&track2_path).unwrap();
        let tag = lofty::prelude::TaggedFileExt::primary_tag_mut(&mut tagged).unwrap();
        tag.set_artist("Artist B".into());
        tag.set_title("02 None".into());
        tag.save_to_path(&track2_path, options).unwrap();
    }

    // Track 3: MP3 with MPEG-frame SYLT lyrics only.
    let track3_path = audio_dir.join("03_frames.mp3");
    std::fs::copy(fixtures.join("sine.mp3"), &track3_path).unwrap();
    {
        let mut tag = Id3v2Tag::default();
        tag.set_artist("Artist C".into());
        tag.set_title("03 Frames".into());
        insert_sylt(
            &mut tag,
            TimestampFormat::MPEG,
            vec![(12, "Frame line 1".into()), (48, "Frame line 2".into())],
        );
        tag.save_to_path(&track3_path, options).unwrap();
    }

    let players = Arc::new(SimPlayers::default());
    let app = open_app(
        TapeAppConfig::new("test-device", dir.path().join("tape.db")),
        TapeAppServices {
            player: players,
            ..storage_services(dir.path(), Some(Arc::default()))
        },
    );
    let view = app_with_library(&app);
    import(&view, &audio_dir, |progress| progress.imported == 3);
    view.commands
        .dispatch(crate::AppCommand::Catalog(
            crate::CatalogCommand::RefreshLibrary,
        ))
        .unwrap();
    wait_for(view.views.catalog.updates.clone(), |catalog| {
        track_rows(catalog).len() == 3
    });
    let all = rows(&view);
    assert_eq!(all.len(), 3);

    // Play from Track 1 (Artist A -> Artist B -> Artist C in default track sort).
    play(&view, &all[0]);

    let p1 = wait_for(view.views.player.updates.clone(), |p| {
        p.as_ref()
            .is_some_and(|p| p.track_id.as_ref() == Some(&all[0].id))
    })
    .unwrap();
    assert!(p1.has_lyrics());
    let l1 = p1.lyrics.as_deref().unwrap();
    assert_eq!(l1.plain.as_deref(), Some("Plain verse 1"));
    assert_eq!(
        l1.timed.as_ref().map(|t| (t.unit, t.cues.len())),
        Some((crate::LyricTimeUnit::Milliseconds, 1))
    );
    let tl1 = wait_for(view.views.tracklist.updates.clone(), |t| {
        t.total_count == 3 && t.head == Some(0)
    });
    assert_eq!(tl1.remaining_count(), 2);

    // Skip to Track 2 (no lyrics): lyrics must clear immediately, remaining count drops to 1.
    dispatch(
        &view,
        crate::AppCommand::Playback(crate::PlaybackCommand::Skip),
    );
    let p2 = wait_for(view.views.player.updates.clone(), |p| {
        p.as_ref()
            .is_some_and(|p| p.track_id.as_ref() == Some(&all[1].id))
    })
    .unwrap();
    assert!(!p2.has_lyrics());
    assert_eq!(p2.lyrics, None);
    let tl2 = wait_for(view.views.tracklist.updates.clone(), |t| {
        t.total_count == 3 && t.head == Some(1)
    });
    assert_eq!(tl2.remaining_count(), 1);

    // Skip to Track 3 (MPEG-frame timed lyrics only): remaining count drops to 0.
    dispatch(
        &view,
        crate::AppCommand::Playback(crate::PlaybackCommand::Skip),
    );
    let p3 = wait_for(view.views.player.updates.clone(), |p| {
        p.as_ref()
            .is_some_and(|p| p.track_id.as_ref() == Some(&all[2].id))
    })
    .unwrap();
    assert!(p3.has_lyrics());
    let l3 = p3.lyrics.as_deref().unwrap();
    assert_eq!(l3.plain, None);
    assert_eq!(
        l3.timed.as_ref().map(|t| (t.unit, t.cues.len())),
        Some((crate::LyricTimeUnit::MpegFrames, 2))
    );
    let tl3 = wait_for(view.views.tracklist.updates.clone(), |t| {
        t.total_count == 3 && t.head == Some(2)
    });
    assert_eq!(tl3.remaining_count(), 0);
}

#[test]
fn phone_controls_a_paired_player_without_downloading_or_changing_its_own_queue() {
    use crate::{AppCommand, Order, PlaybackCommand, QueueSource};
    let laptop_dir = tempfile::tempdir().unwrap();
    let phone_dir = tempfile::tempdir().unwrap();
    let dir = laptop_dir.path();
    let laptop = open_networked_app(
        dir,
        "Laptop",
        None,
        TapeAppServices {
            player: Arc::new(SimPlayers::default()),
            ..storage_services(dir, Some(Arc::default()))
        },
    );
    let desktop = app_with_library(&laptop);
    import(&desktop, &music(dir, SIMPLE), |i| i.imported == 2);
    let phone = open_networked(phone_dir.path(), "Phone");
    let controller = invite_and_join(&laptop, &desktop, &phone);
    until_reported("remote tracks", &controller, |rows| rows.len() == 2);
    let id = desktop
        .views
        .library_info
        .updates
        .borrow()
        .device_id
        .clone();
    let remote = controller.views.remote.updates.clone();
    dispatch(&controller, AppCommand::PlayerPicker(true));
    wait_for(remote.clone(), |v| v.status.summaries.contains_key(&id));
    dispatch(&controller, AppCommand::PlayerPicker(false));
    dispatch(
        &controller,
        AppCommand::Catalog(crate::CatalogCommand::SetLocalOnly(true)),
    );
    wait_for(controller.views.catalog.updates.clone(), |v| {
        v.listing().is_some_and(|l| l.local_only)
    });
    dispatch(&controller, AppCommand::SelectPlayer(Some(id)));
    wait_for(remote.clone(), |v| v.status.connected);
    let listing = wait_for(controller.views.catalog.updates.clone(), |v| {
        v.availability().is_some_and(|r| r.blobs.len() == 2)
    });
    let version = listing.listing().unwrap().version;
    let play = |cmd| dispatch(&controller, AppCommand::Playback(cmd));
    play(PlaybackCommand::Play {
        version,
        order: Order::Canonic,
    });
    let playing = wait_for(remote.clone(), |v| {
        v.player.is_some() && v.tracklist.total_count == 2
    });
    let first = playing.tracklist.rows[0].id.clone();
    assert_eq!(playing.status.available.len(), 2);
    dispatch(
        &controller,
        AppCommand::Catalog(crate::CatalogCommand::RecordSearchHistory(
            crate::SearchItem::Track(first.clone()),
        )),
    );
    let palette = controller.views.search_palette.updates.clone();
    wait_for(palette.clone(), |v| {
        matches!(
            v.history.first(),
            Some(crate::SearchResultViewModel::Track(track))
                if !track.local && track.playable_on.map(|id| id.to_string()) == playing.status.device
        )
    });
    play(PlaybackCommand::Pause);
    wait_for(desktop.views.player.updates.clone(), |p| {
        p.as_ref()
            .is_some_and(|p| p.state == crate::PlaybackState::Paused)
    });
    // A definite refusal must not discard the next command or change the list.
    play(PlaybackCommand::AddToQueue(QueueSource::Albums(vec![
        tape_core::AlbumId("unreported".into()),
    ])));
    play(PlaybackCommand::AddToQueue(QueueSource::Track(first)));
    wait_for(remote.clone(), |v| v.tracklist.queue_len == 1);
    play(PlaybackCommand::Play {
        version,
        order: Order::Canonic,
    });
    let prompt = wait_for(remote.clone(), |v| v.tracklist.replacement.is_some());
    assert!(
        desktop
            .views
            .tracklist
            .updates
            .borrow()
            .replacement
            .is_none()
    );
    play(PlaybackCommand::ConfirmTracklistReplacement {
        request_id: prompt.tracklist.replacement.unwrap(),
        replace: false,
    });
    wait_for(remote.clone(), |v| {
        v.tracklist.replacement.is_none() && v.tracklist.total_count == 3
    });
    // A late cancellation is harmless, even after the request was answered.
    play(PlaybackCommand::ConfirmTracklistReplacement {
        request_id: prompt.tracklist.replacement.unwrap(),
        replace: false,
    });
    // A row command from the preceding page cannot remove a different entry.
    play(PlaybackCommand::RemoveTracklistEntry {
        version: playing.tracklist.version,
        position: 1,
    });
    play(PlaybackCommand::SetRepeat(crate::Repeat::One));
    let updated = wait_for(remote.clone(), |v| v.tracklist.repeat == crate::Repeat::One);
    assert_eq!(updated.tracklist.total_count, 3);
    play(PlaybackCommand::RemoveTracklistEntry {
        version: updated.tracklist.version,
        position: 1,
    });
    wait_for(remote.clone(), |v| v.tracklist.total_count == 2);
    dispatch(
        &controller,
        AppCommand::QuickPlayback {
            device: updated.status.device.unwrap(),
            play: true,
        },
    );
    wait_for(remote.clone(), |v| {
        v.player
            .as_ref()
            .is_some_and(|p| p.state == crate::PlaybackState::Playing)
    });
    dispatch(
        &controller,
        AppCommand::LocalPlayback(PlaybackCommand::Pause),
    );
    dispatch(&controller, AppCommand::SelectPlayer(None));
    wait_for(remote, |v| v.status.device.is_none());
    wait_for(palette, |v| {
        matches!(
            v.history.first(),
            Some(crate::SearchResultViewModel::Track(track)) if !track.local && track.playable_on.is_none()
        )
    });
    wait_for(controller.views.catalog.updates.clone(), |v| {
        v.listing().is_some_and(|l| l.local_only)
    });
    assert_eq!(controller.views.tracklist.updates.borrow().total_count, 0);
    assert_eq!(desktop.views.tracklist.updates.borrow().total_count, 2);
    assert_eq!(downloaded(&phone).0, 0);

    // A player that goes away gives way to this device, without an error.
    let remote = controller.views.remote.updates.clone();
    dispatch(&controller, AppCommand::SelectPlayer(playing.status.device));
    wait_for(remote.clone(), |v| v.status.connected);
    let notice = controller.views.status.updates.borrow().notice.clone();
    laptop.shutdown();
    wait_for(remote.clone(), |v| !v.status.connected);
    dispatch(
        &controller,
        AppCommand::Playback(PlaybackCommand::TogglePlayback),
    );
    wait_for(remote, |v| v.status.device.is_none());
    wait_for(controller.views.catalog.updates.clone(), |v| {
        v.listing().is_some_and(|l| l.local_only)
    });
    assert_eq!(controller.views.status.updates.borrow().notice, notice);
}

#[test]
fn picker_volume_controls_an_idle_peer_without_selecting_it() {
    use crate::{AppCommand, OutputVolume, VolumeControl};
    use std::sync::atomic::{AtomicU8, Ordering};
    struct Mixer(AtomicU8);
    impl VolumeControl for Mixer {
        fn outputs(&self) -> Vec<OutputVolume> {
            vec![OutputVolume {
                id: "output-1".into(),
                name: "Speakers".into(),
                percent: self.0.load(Ordering::SeqCst),
                muted: false,
            }]
        }
        fn set(&self, id: &str, percent: u8) -> Result<(), String> {
            assert_eq!(id, "output-1");
            self.0.store(percent, Ordering::SeqCst);
            Ok(())
        }
    }

    let a = tempfile::tempdir().unwrap();
    let b = tempfile::tempdir().unwrap();
    let mixer = Arc::new(Mixer(AtomicU8::new(30)));
    let laptop = open_networked_app(
        a.path(),
        "Laptop",
        None,
        TapeAppServices {
            volume: Some(mixer.clone()),
            ..storage_services(a.path(), Some(Arc::default()))
        },
    );
    let phone = open_networked(b.path(), "Phone");
    let (desktop, controller) = create_and_join(&laptop, &phone);
    let id = desktop
        .views
        .library_info
        .updates
        .borrow()
        .device_id
        .clone();
    let remote = controller.views.remote.updates.clone();
    dispatch(&controller, AppCommand::PlayerPicker(true));
    let level = |percent| {
        wait_for(remote.clone(), |v| {
            v.status
                .summaries
                .get(&id)
                .is_some_and(|s| s.outputs.iter().any(|o| o.percent == percent))
        })
    };
    let initial = level(30);
    let summary = &initial.status.summaries[&id];
    let set = |session: &str, output: &str, percent| AppCommand::SetRemoteVolume {
        device: id.clone(),
        session: session.into(),
        output: output.into(),
        percent,
    };
    let (_, crate::tape::TapeState::App(state)) = phone.current_session_state() else {
        panic!("expected library")
    };
    for invalid in [
        set("expired", "output-1", 90),
        set(&summary.session, "old-output", 90),
        set(&summary.session, "output-1", 101),
    ] {
        assert!(
            phone
                .inner
                .runtime
                .block_on(crate::controller::app::handle(
                    &phone,
                    state.clone(),
                    invalid
                ))
                .is_err()
        );
    }
    dispatch(&controller, set(&summary.session, "output-1", 47));
    assert!(level(47).status.device.is_none());
    assert_eq!(mixer.0.load(Ordering::SeqCst), 47);
    mixer.0.store(18, Ordering::SeqCst);
    assert!(level(18).status.device.is_none());
    dispatch(&controller, AppCommand::PlayerPicker(false));
    wait_for(remote, |v| v.status.summaries.is_empty());
}

#[test]
fn tracklist_following_includes_fifty_rows_on_both_sides() {
    use crate::playback::page_range;
    assert_eq!(page_range(0, None, None), 0..0);
    assert_eq!(page_range(200, Some(12), None), 0..63);
    assert_eq!(page_range(200, Some(60), None), 10..111);
    assert_eq!(page_range(200, Some(199), None), 149..200);
    assert_eq!(page_range(200, Some(60), Some(0)), 0..100);
}

mod sharing;
