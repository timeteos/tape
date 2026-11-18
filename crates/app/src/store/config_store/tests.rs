use super::{ConfigStore, CreateLibraryInput, DEVICE_SETTINGS_KEY, PeerId, SocketAddr, params};
use crate::{
    DeviceSettings, ListingKind, NotificationPreferences, RailSide, RowDensity, TapeAppConfig,
    TapeAppServices, TextSize, ThemeChoice, TrackColumns,
};
use tape_core::{LibraryId, TagId, ops::DeviceId};

async fn library(store: &ConfigStore, id: &str, device: u64) -> super::LibraryInfo {
    store
        .create(CreateLibraryInput {
            name: "Music".to_owned(),
            db_path: store.library_db_path(&id.into(), DeviceId(device)).unwrap(),
            library_id: id.into(),
        })
        .await
        .unwrap()
}

const ID: &str = "0b5b9d1e-6f2c-4a57-9a1e-3c7b2d8f4e10";

#[tokio::test]
async fn device_settings_round_trip_after_reopening_the_config_store() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("device.db");
    let store = ConfigStore::open(path.clone()).await.unwrap();
    assert_eq!(store.device_settings().await, DeviceSettings::default());
    let settings = DeviceSettings {
        theme: ThemeChoice::Dark,
        row_density: RowDensity::Compact,
        text_size: TextSize::Large,
        columns: TrackColumns {
            number: false,
            artist: false,
            album: false,
            year: false,
            duration: false,
        },
        rail_side: RailSide::Right,
        notifications: NotificationPreferences {
            download_errors: false,
            now_playing: true,
        },
        auto_download_margin_bytes: 10_000_000_000,
        ..DeviceSettings::default()
    };
    store.set_device_settings(&settings).await.unwrap();
    drop(store);

    let reopened = ConfigStore::open(path).await.unwrap();
    assert_eq!(reopened.device_settings().await, settings);
}

#[tokio::test]
async fn unreadable_device_settings_use_defaults() {
    let dir = tempfile::tempdir().unwrap();
    let store = ConfigStore::open(dir.path().join("device.db"))
        .await
        .unwrap();
    let settings = DeviceSettings {
        theme: ThemeChoice::Dark,
        ..DeviceSettings::default()
    };
    let mut envelope: serde_json::Value =
        serde_json::from_str(&settings.encode().unwrap()).unwrap();
    let version = envelope["version"].as_u64().unwrap();
    envelope["version"] = (version + 1).into();
    let unsupported_version = envelope.to_string();
    envelope["version"] = version.into();
    envelope["settings"]
        .as_object_mut()
        .unwrap()
        .remove("listings");
    let incomplete = envelope.to_string();
    for json in [
        "{",
        r#"{"theme":"Dark"}"#,
        &unsupported_version,
        &incomplete,
    ] {
        store.set_meta(DEVICE_SETTINGS_KEY, json).await.unwrap();
        assert_eq!(store.device_settings().await, DeviceSettings::default());
    }
}

#[tokio::test]
async fn overlapping_settings_edits_keep_both_changes() {
    let dir = tempfile::tempdir().unwrap();
    let config = TapeAppConfig::new("machine", dir.path().join("device.db"));
    let device = crate::device::Device::open(&config, &TapeAppServices::default())
        .await
        .unwrap();
    let tag = TagId("tag".to_owned());
    let selection = crate::TagSelection::from_sorted_tags(Some(std::slice::from_ref(&tag)));
    let library_id = LibraryId::from(ID);
    let listing = device.update_settings(|settings| {
        settings.set_listing_kind(selection.clone(), ListingKind::Tracks);
    });
    let download =
        device.update_settings(|settings| settings.set_auto_download_tag(&library_id, &tag, true));
    tokio::pin!(listing, download);

    // Poll both edits while the database is busy. If both snapshot the
    // original settings, the second write will lose the first one's change.
    let connection = device.store.connection.lock().await;
    tokio::select! {
        biased;
        _ = &mut listing => panic!("listing edit did not wait for the database"),
        _ = &mut download => panic!("tag edit did not wait for the database"),
        () = std::future::ready(()) => {}
    }
    drop(connection);
    let (listing, download) = tokio::join!(listing, download);
    listing.unwrap();
    download.unwrap();

    let settings = device.store.device_settings().await;
    assert_eq!(
        settings.listings[&selection].kind,
        Some(ListingKind::Tracks)
    );
    assert_eq!(
        settings.auto_download_tags[&library_id],
        [tag.clone()].into()
    );
    assert_eq!(device.settings.current(), settings);
}

async fn raw_db_path(store: &ConfigStore) -> String {
    let connection = store.connection.lock().await;
    let mut rows = connection
        .query("SELECT db_path FROM libraries", ())
        .await
        .unwrap();
    rows.next().await.unwrap().unwrap().get(0).unwrap()
}

#[tokio::test]
async fn a_library_record_follows_the_data_folder_when_it_moves() {
    let tempdir = tempfile::tempdir().unwrap();
    let old = tempdir.path().join("old");
    let new = tempdir.path().join("new");
    let store = ConfigStore::open(old.join("device.db")).await.unwrap();
    let created = library(&store, ID, 1).await;
    std::fs::write(&created.db_path, b"catalog").unwrap();
    assert_eq!(
        raw_db_path(&store).await,
        format!("libraries/{ID}/0000000000000001/catalog.db")
    );
    drop(store);
    std::fs::rename(&old, &new).unwrap();

    let store = ConfigStore::open(new.join("device.db")).await.unwrap();
    let active = store.active_library().await.unwrap().unwrap();
    assert_eq!(
        active.db_path,
        new.join(format!("libraries/{ID}/0000000000000001/catalog.db"))
    );
}

#[tokio::test]
async fn an_absolute_path_inside_the_root_becomes_relative_at_open() {
    let tempdir = tempfile::tempdir().unwrap();
    let db_path = tempdir.path().join("device.db");
    let store = ConfigStore::open(db_path.clone()).await.unwrap();
    let inside = store.library_db_path(&ID.into(), DeviceId(1)).unwrap();
    std::fs::create_dir_all(inside.parent().unwrap()).unwrap();
    std::fs::write(&inside, b"catalog").unwrap();
    let elsewhere = tempfile::tempdir().unwrap();
    let outside = elsewhere.path().join("catalog.db");
    std::fs::write(&outside, b"catalog").unwrap();
    for (path, name) in [(&inside, "inside"), (&outside, "outside")] {
        store
            .write(
                "INSERT INTO libraries (name, db_path, created_at_ms, library_id) \
                 VALUES (?1, ?2, 0, ?3)",
                params![name, path.to_str().unwrap(), ID],
            )
            .await
            .unwrap();
    }
    drop(store);

    let store = ConfigStore::open(db_path).await.unwrap();
    let connection = store.connection.lock().await;
    let mut rows = connection
        .query("SELECT db_path FROM libraries ORDER BY id", ())
        .await
        .unwrap();
    let mut stored = Vec::new();
    while let Some(row) = rows.next().await.unwrap() {
        stored.push(row.get::<String>(0).unwrap());
    }
    assert_eq!(
        stored,
        [
            format!("libraries/{ID}/0000000000000001/catalog.db"),
            outside.to_str().unwrap().to_owned()
        ]
    );
}

#[tokio::test]
async fn a_library_whose_database_is_missing_is_forgotten_at_open() {
    let tempdir = tempfile::tempdir().unwrap();
    let db_path = tempdir.path().join("device.db");
    let store = ConfigStore::open(db_path.clone()).await.unwrap();
    library(&store, ID, 1).await;
    assert!(store.active_library().await.unwrap().is_some());
    drop(store);

    let store = ConfigStore::open(db_path).await.unwrap();
    assert!(store.libraries().await.unwrap().is_empty());
    assert!(store.active_library().await.unwrap().is_none());
}

#[tokio::test]
async fn a_data_directory_copied_to_another_machine_is_a_member_of_nothing() {
    // ADR 0001, "Device id": its libraries carry the other
    // machine's device ids, which this one must never write under.
    let tempdir = tempfile::tempdir().unwrap();
    let store = ConfigStore::open(tempdir.path().join("device.db"))
        .await
        .unwrap();
    let first = store.device_identity("machine A").await.unwrap();
    library(&store, ID, 1).await;
    // Same machine: same key, same libraries.
    assert_eq!(
        store.device_identity("machine A").await.unwrap().key(),
        first.key()
    );
    assert!(store.active_library().await.unwrap().is_some());
    // Another machine: a new key, and no library to open.
    let second = store.device_identity("machine B").await.unwrap();
    assert_ne!(second.key(), first.key());
    assert!(store.libraries().await.unwrap().is_empty());
    assert!(store.active_library().await.unwrap().is_none());
}

#[test]
fn a_library_id_from_another_device_cannot_name_another_path() {
    let runtime = tokio::runtime::Runtime::new().unwrap();
    let tempdir = tempfile::tempdir().unwrap();
    let store = runtime
        .block_on(ConfigStore::open(tempdir.path().join("device.db")))
        .unwrap();
    let path = store.library_db_path(&ID.into(), DeviceId(0xab)).unwrap();
    assert_eq!(
        path,
        tempdir
            .path()
            .join("libraries")
            .join(ID)
            .join("00000000000000ab")
            .join("catalog.db")
    );
    for hostile in [
        "/etc",
        "../../x",
        "",
        "lib",
        &ID.to_uppercase(),
        &format!("{ID}/.."),
    ] {
        assert!(
            store.library_db_path(&hostile.into(), DeviceId(1)).is_err(),
            "{hostile:?}"
        );
    }
}

#[tokio::test]
async fn joining_again_keeps_one_record_and_drops_the_old_copy() {
    let tempdir = tempfile::tempdir().unwrap();
    let store = ConfigStore::open(tempdir.path().join("device.db"))
        .await
        .unwrap();
    let old = library(&store, ID, 1).await;
    let old_folder = old.db_path.parent().unwrap().to_owned();
    std::fs::create_dir_all(&old_folder).unwrap();
    std::fs::write(&old.db_path, b"old copy").unwrap();
    let new = library(&store, ID, 2).await;
    // Both records exist until the new copy is ready.
    assert_eq!(store.libraries().await.unwrap().len(), 2);
    store.forget_other_copies(&ID.into(), new.id).await.unwrap();
    let libraries = store.libraries().await.unwrap();
    assert_eq!(
        libraries.iter().map(|l| l.id).collect::<Vec<_>>(),
        vec![new.id]
    );
    assert_eq!(store.active_library().await.unwrap().unwrap().id, new.id);
    assert!(!old_folder.exists());
}

#[tokio::test]
async fn an_old_copy_in_a_parent_folder_goes_without_the_new_one() {
    // A copy from the older layout, `libraries/<id>/catalog.db`: the new
    // membership folder is inside its folder.
    let tempdir = tempfile::tempdir().unwrap();
    let store = ConfigStore::open(tempdir.path().join("device.db"))
        .await
        .unwrap();
    let old_path = tempdir.path().join("libraries").join(ID).join("catalog.db");
    std::fs::create_dir_all(old_path.parent().unwrap()).unwrap();
    std::fs::write(&old_path, b"old copy").unwrap();
    std::fs::write(old_path.with_file_name("catalog.db-wal"), b"journal").unwrap();
    store
        .create(CreateLibraryInput {
            name: "Music".to_owned(),
            db_path: old_path.clone(),
            library_id: ID.into(),
        })
        .await
        .unwrap();
    let new = library(&store, ID, 2).await;
    std::fs::create_dir_all(new.db_path.parent().unwrap()).unwrap();
    std::fs::write(&new.db_path, b"new copy").unwrap();
    store.forget_other_copies(&ID.into(), new.id).await.unwrap();
    assert!(!old_path.exists());
    assert!(!old_path.with_file_name("catalog.db-wal").exists());
    assert_eq!(std::fs::read(&new.db_path).unwrap(), b"new copy");
}

#[tokio::test]
async fn open_creates_parent_directory_and_database_file() {
    let tempdir = tempfile::tempdir().unwrap();
    let db_path = tempdir.path().join("missing").join("config.db");

    let _store = ConfigStore::open(db_path.clone()).await.unwrap();

    assert!(db_path.parent().unwrap().exists());
    assert!(db_path.exists());
}

#[tokio::test]
async fn create_library_sets_active_library() {
    let tempdir = tempfile::tempdir().unwrap();
    let store = ConfigStore::open(tempdir.path().join("config.db"))
        .await
        .unwrap();
    let library_db = tempdir
        .path()
        .join("libraries")
        .join("default")
        .join("catalog.db");

    let created = store
        .create(CreateLibraryInput {
            name: "Tape Library".to_owned(),
            db_path: library_db.clone(),
            library_id: uuid::Uuid::new_v4().to_string().into(),
        })
        .await
        .unwrap();

    assert_eq!(created.db_path, library_db);
    assert_eq!(store.libraries().await.unwrap(), vec![created.clone()]);
    assert_eq!(store.active_library().await.unwrap(), Some(created));
}

#[tokio::test]
async fn the_device_identity_is_kept_on_the_same_machine_and_redrawn_on_another() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("config.db");
    let store = ConfigStore::open(path.clone()).await.unwrap();
    let key = |store: &ConfigStore, machine: &'static str| {
        let store = store.clone();
        async move { store.device_identity(machine).await.unwrap().key() }
    };
    let first = key(&store, "machine-a").await;
    assert_eq!(key(&store, "machine-a").await, first);
    drop(store);

    // Reopened on the same machine (restarted, or restored from a
    // backup there): same identity.
    let store = ConfigStore::open(path.clone()).await.unwrap();
    assert_eq!(key(&store, "machine-a").await, first);

    // The same directory on another machine: a new identity, kept from
    // then on.
    let second = key(&store, "machine-b").await;
    assert_ne!(second, first);
    assert_eq!(key(&store, "machine-b").await, second);
}

#[tokio::test]
async fn addresses_are_kept_in_the_order_given() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("config.db");
    let store = ConfigStore::open(path.clone()).await.unwrap();
    let peer = PeerId::from("00000000000000aa");
    let other = PeerId::from("00000000000000bb");
    let address = |last: u8| SocketAddr::from(([192, 168, 1, last], 47474));
    store
        .set_peer_addresses(&peer, &[address(3), address(1), address(2)])
        .await
        .unwrap();
    store
        .set_peer_addresses(&other, &[address(9)])
        .await
        .unwrap();
    // Replaced, not merged; other peers untouched.
    store
        .set_peer_addresses(&peer, &[address(2), address(3)])
        .await
        .unwrap();
    drop(store);
    let store = ConfigStore::open(path).await.unwrap();
    let stored = store.peer_addresses().await.unwrap();
    assert_eq!(stored[&peer], [address(2), address(3)]);
    assert_eq!(stored[&other], [address(9)]);
}

#[tokio::test]
async fn two_fresh_stores_draw_different_ids() {
    let dir = tempfile::tempdir().unwrap();
    let a = ConfigStore::open(dir.path().join("a.db")).await.unwrap();
    let b = ConfigStore::open(dir.path().join("b.db")).await.unwrap();
    assert_ne!(
        a.device_identity("machine").await.unwrap().key(),
        b.device_identity("machine").await.unwrap().key()
    );
}
