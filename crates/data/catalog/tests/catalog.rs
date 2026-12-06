//! The catalog's API: writing, reading, reopening, and exchanging
//! operations between two catalogs.

mod common;

use common::{availability, empty_catalog, memory_catalog, snapshot};
use tape_catalog::{Catalog, CatalogError};
use tape_core::ops::{
    self, Clock, DeviceId, NewTrack, OpId, Operation, OperationKind, Timestamp, TrackField,
    TrackValue,
};
use tape_core::{
    AlbumGroupQuery, ArtistId, BlobId, Placement, TagQuery, TrackFilter, TrackQuery, TrackSort,
};

const LAPTOP: DeviceId = DeviceId(0x1a);
const PHONE: DeviceId = DeviceId(0x2b);

#[tokio::test]
async fn artist_images_replicate_and_follow_a_rename() {
    let a = memory_catalog(LAPTOP).await;
    let b = empty_catalog(PHONE).await;
    let track = a
        .register_tracks(vec![new_track("One More Time", "Discovery", 1)])
        .await
        .unwrap()
        .remove(0);
    let artist = ArtistId("artist:Daft Punk".into());
    let renamed = ArtistId("artist:Daft Punk Duo".into());
    let avatar = BlobId([67; 32]);
    let banner = BlobId([68; 32]);

    // Before setting a default photo, the artist shows up in artists_missing_image.
    assert_eq!(a.artists_missing_image().await.unwrap().len(), 1);

    a.write(vec![OperationKind::SetArtistImage {
        artist: artist.clone(),
        image: Some(ops::Cover {
            blob: avatar,
            size: 500,
        }),
    }])
    .await
    .unwrap();
    assert!(a.artists_missing_image().await.unwrap().is_empty());
    sync(&a, &b).await;
    let loaded = b
        .artist_images_by_ids(std::slice::from_ref(&artist))
        .await
        .unwrap()[&artist];
    assert_eq!(
        loaded,
        tape_catalog::ArtistImages {
            image: Some(avatar),
            banner: None,
        }
    );
    // Detail falls back to the default photo when no banner is set.
    assert_eq!(loaded.detail(), Some(avatar));
    assert_eq!(b.covers().await.unwrap()[0].blob_id, avatar);
    assert!(b.used_among(&[avatar]).await.unwrap().contains(&avatar));
    assert_eq!(
        b.file_titles(&[avatar]).await.unwrap()[&avatar],
        "Daft Punk"
    );

    // Setting the optional header photo updates banner independently without overwriting image.
    b.write(vec![OperationKind::SetArtistBanner {
        artist: artist.clone(),
        image: Some(ops::Cover {
            blob: banner,
            size: 900,
        }),
    }])
    .await
    .unwrap();
    sync(&b, &a).await;
    let loaded = a
        .artist_images_by_ids(std::slice::from_ref(&artist))
        .await
        .unwrap()[&artist];
    assert_eq!(
        loaded,
        tape_catalog::ArtistImages {
            image: Some(avatar),
            banner: Some(banner),
        }
    );
    assert_eq!(loaded.detail(), Some(banner));
    assert!(a.used_among(&[avatar, banner]).await.unwrap().len() == 2);
    assert_eq!(
        a.file_titles(&[banner]).await.unwrap()[&banner],
        "Daft Punk"
    );

    a.rename_artist(
        "Daft Punk".into(),
        vec![tape_catalog::TrackEdit {
            track,
            field: TrackField::Artist,
            before: Some(TrackValue::Artist("Daft Punk".into())),
            after: Some(TrackValue::Artist("Daft Punk Duo".into())),
        }],
    )
    .await
    .unwrap();
    sync(&a, &b).await;
    let ids = [artist, renamed.clone()];
    let images = b.artist_images_by_ids(&ids).await.unwrap();
    assert_eq!(
        images,
        [(
            renamed.clone(),
            tape_catalog::ArtistImages {
                image: Some(avatar),
                banner: Some(banner),
            }
        )]
        .into()
    );

    b.write(vec![
        OperationKind::SetArtistImage {
            artist: renamed.clone(),
            image: None,
        },
        OperationKind::SetArtistBanner {
            artist: renamed,
            image: None,
        },
    ])
    .await
    .unwrap();
    sync(&b, &a).await;
    assert!(a.artist_images_by_ids(&ids).await.unwrap().is_empty());
    assert!(a.covers().await.unwrap().is_empty());
    assert!(a.used_among(&[avatar, banner]).await.unwrap().is_empty());
}

#[tokio::test]
async fn tag_fields_merge_independently_and_images_are_covers() {
    use ops::{TagField, TagValue};
    let a = memory_catalog(LAPTOP).await;
    let b = empty_catalog(PHONE).await;
    let tag = a.create_tag("Evening").await.unwrap();
    sync(&a, &b).await;
    let blob = BlobId([67; 32]);
    let description = |text: &str| Some(TagValue::Description(text.into()));
    let image = Some(TagValue::Image { blob, size: 500 });
    assert!(
        a.edit_tag_field(&tag, TagField::Description, description("Quiet music"))
            .await
            .unwrap()
    );
    assert!(
        b.edit_tag_field(&tag, TagField::Image, image.clone())
            .await
            .unwrap()
    );
    // The same value again writes nothing.
    assert!(
        !b.edit_tag_field(&tag, TagField::Image, image.clone())
            .await
            .unwrap()
    );
    sync(&a, &b).await;
    sync(&b, &a).await;
    let read = a.tag(&tag).await.unwrap().unwrap();
    assert_eq!(read.description.as_deref(), Some("Quiet music"));
    assert_eq!(read.image, Some((blob, 500)));
    assert_eq!(a.list_tags().await.unwrap()[0], read);
    assert_eq!(a.covers().await.unwrap()[0].blob_id, blob);
    assert!(a.used_among(&[blob]).await.unwrap().contains(&blob));
    assert_eq!(a.file_titles(&[blob]).await.unwrap()[&blob], "Evening");
    a.edit_tag_field(&tag, TagField::Description, None)
        .await
        .unwrap();
    b.edit_tag_field(&tag, TagField::Description, description("New"))
        .await
        .unwrap();
    sync(&a, &b).await;
    sync(&b, &a).await;
    assert_eq!(a.tag(&tag).await.unwrap(), b.tag(&tag).await.unwrap());
    a.edit_tag_field(&tag, TagField::Image, None).await.unwrap();
    assert!(a.covers().await.unwrap().is_empty());
    assert!(a.used_among(&[blob]).await.unwrap().is_empty());
    a.edit_tag_field(&tag, TagField::Image, image)
        .await
        .unwrap();
    sync(&a, &b).await;
    a.delete_tag(&tag).await.unwrap();
    b.edit_tag_field(&tag, TagField::Description, description("Too late"))
        .await
        .unwrap();
    sync(&b, &a).await;
    sync(&a, &b).await;
    assert!(a.tag(&tag).await.unwrap().is_none());
    assert!(b.tag(&tag).await.unwrap().is_none());
    assert!(a.covers().await.unwrap().is_empty());
    assert!(a.used_among(&[blob]).await.unwrap().is_empty());
}

#[tokio::test]
async fn creation_commits_membership_and_credential_before_the_first_sync() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("created.db");
    let secret = ops::DiscoverySecret([42; 32]);
    let catalog = Catalog::create_with_secret(common::config(LAPTOP, &path), secret)
        .await
        .unwrap();
    let operations = catalog.operations().await.unwrap();
    assert_eq!(operations.len(), 2);
    assert!(matches!(
        operations[0].kind,
        OperationKind::AddDevice { .. }
    ));
    assert_eq!(
        operations[1].kind,
        OperationKind::InitializeDiscoverySecret { secret }
    );
    drop(catalog);
    let reopened = Catalog::open(&path).await.unwrap();
    assert_eq!(reopened.device_id(), LAPTOP);
    assert_eq!(reopened.discovery_secret().await.unwrap(), Some(secret));
}

fn new_track(title: &str, album: &str, blob: u8) -> NewTrack {
    NewTrack {
        blob: ops::BlobId([blob; 32]),
        size: 4_000,
        duration_seconds: 200,
        title: title.into(),
        artist: "Daft Punk".into(),
        album: Some(album.into()),
        album_artist: None,
        artist_sort_name: None,
        album_artist_sort_name: None,
        track_number: Some(u32::from(blob)),
        disc_number: None,
        year: Some(2001),
        cover: None,
    }
}

/// Send everything `to` is missing from `from`, as the protocol would.
async fn sync(from: &Catalog, to: &Catalog) {
    let (operations, more) = from
        .missing_from(&to.clock().await.unwrap(), 10_000)
        .await
        .unwrap();
    assert!(!more);
    to.append(operations).await.unwrap();
}

#[tokio::test]
async fn tracks_and_tags_are_written_and_read_back() {
    let catalog = memory_catalog(LAPTOP).await;
    let tracks = catalog
        .register_tracks(vec![
            new_track("One More Time", "Discovery", 1),
            new_track("Aerodynamic", "Discovery", 2),
            new_track("Da Funk", "Homework", 3),
        ])
        .await
        .unwrap();
    assert_eq!(tracks.len(), 3);

    let tag = catalog.create_tag("french house").await.unwrap();
    catalog.add_tag_to_tracks(&tag, &tracks[..2]).await.unwrap();

    let tagged = catalog
        .count_tracks(TrackFilter::has_tag(tag.clone()))
        .await
        .unwrap();
    assert_eq!(tagged, 2);
    let rows = catalog.track_view_rows(TrackQuery::new()).await.unwrap();
    let one_more_time = rows
        .iter()
        .find(|row| row.title == "One More Time")
        .unwrap();
    assert_eq!(
        catalog.track_tags(&one_more_time.track_id).await.unwrap(),
        vec![tag.clone()]
    );
    assert!(catalog.track_tags(&tracks[2]).await.unwrap().is_empty());
    assert_eq!(one_more_time.album_title, "Discovery");

    let albums = catalog.album_groups(AlbumGroupQuery::new()).await.unwrap();
    let counts: Vec<_> = albums
        .iter()
        .map(|album| (album.title.as_str(), album.track_count))
        .collect();
    assert_eq!(counts, vec![("Discovery", 2), ("Homework", 1)]);
    assert_eq!(
        catalog.count_album_groups(&TrackFilter::All).await.unwrap(),
        2
    );
    catalog
        .acquired_files(vec![ops::BlobId([1; 32])])
        .await
        .unwrap();
    let totals = catalog
        .listing_totals(&TrackFilter::has_tag(tag.clone()))
        .await
        .unwrap();
    assert_eq!(totals.duration_seconds, 400);
    assert_eq!(totals.downloaded_bytes, 4_000);
    assert_eq!(
        catalog
            .count_album_groups(&TrackFilter::has_tag(tag.clone()))
            .await
            .unwrap(),
        1
    );

    let tags = catalog.tags(TagQuery::new()).await.unwrap();
    assert_eq!(tags[0].display_name, "french house");

    catalog
        .remove_tag_from_tracks(&tag, std::slice::from_ref(&tracks[0]))
        .await
        .unwrap();
    catalog.delete_track(&tracks[2]).await.unwrap();
    assert_eq!(catalog.count_tracks(TrackFilter::All).await.unwrap(), 2);
    assert_eq!(
        catalog
            .count_tracks(TrackFilter::has_tag(tag))
            .await
            .unwrap(),
        1
    );
    // The album of the deleted track is gone.
    assert_eq!(
        catalog
            .album_groups(AlbumGroupQuery::new())
            .await
            .unwrap()
            .len(),
        1
    );
}

#[tokio::test]
async fn edits_to_a_missing_track_are_refused_and_nothing_is_written() {
    let catalog = memory_catalog(LAPTOP).await;
    let before = catalog.operations().await.unwrap();
    let ghost = tape_core::TrackId::from(ops::TrackId(OpId::new(LAPTOP, 99)));
    let error = catalog
        .set_track_field(&ghost, TrackValue::Title("x".into()))
        .await
        .unwrap_err();
    assert!(matches!(error, CatalogError::NotFound(_)), "{error:?}");
    assert_eq!(catalog.operations().await.unwrap(), before);
}

#[tokio::test]
async fn a_reopened_catalog_continues_its_sequence() {
    let dir = tempfile::tempdir().unwrap();
    let config = common::config(LAPTOP, dir.path().join("library.db"));
    let phone = memory_catalog(PHONE).await;
    phone.create_tag("from the phone").await.unwrap();

    let catalog = Catalog::create(config.clone()).await.unwrap(); // its membership
    sync(&phone, &catalog).await;
    catalog.create_tag("one").await.unwrap(); // Observed + tag
    drop(catalog);

    let reopened = Catalog::open(config.db_path).await.unwrap();
    assert_eq!(
        reopened.library_info().await.unwrap().library_name,
        "Test library"
    );
    let written = reopened
        .write(vec![OperationKind::RegisterTag { name: "two".into() }])
        .await
        .unwrap();
    // No new Observed (nothing new was learned), and the sequence continues.
    assert_eq!(written.len(), 1);
    assert_eq!(written[0].id, OpId::new(LAPTOP, 4));
}

#[tokio::test]
async fn opening_a_file_that_is_not_a_catalog_fails() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("other.db");
    let database = turso::Builder::new_local(path.to_str().unwrap())
        .build()
        .await
        .unwrap();
    database
        .connect()
        .unwrap()
        .execute("CREATE TABLE something (x INTEGER)", ())
        .await
        .unwrap();
    let result = Catalog::open(path).await;
    assert!(matches!(result, Err(CatalogError::Schema(_))));
}

#[tokio::test]
async fn two_catalogs_converge_on_concurrent_renames_and_untags() {
    let laptop = memory_catalog(LAPTOP).await;
    let phone = memory_catalog(PHONE).await;
    let track = laptop
        .register_tracks(vec![new_track("Song", "Album", 1)])
        .await
        .unwrap()
        .remove(0);
    let tag = laptop.create_tag("jazz").await.unwrap();
    laptop
        .add_tag_to_tracks(&tag, std::slice::from_ref(&track))
        .await
        .unwrap();
    sync(&laptop, &phone).await;

    // Concurrently: the laptop renames and untags; the phone renames later
    // in time and tags the track again.
    let tag_op = ops::TagId::try_from(&tag).unwrap();
    let track_op = ops::TrackId::try_from(&track).unwrap();
    laptop
        .write_at(
            Timestamp(u64::MAX / 4),
            vec![
                OperationKind::RenameTag {
                    tag: tag_op,
                    name: "Jazz".into(),
                },
                OperationKind::RemoveTagFromTrack {
                    track: track_op,
                    tag: tag_op,
                },
            ],
        )
        .await
        .unwrap();
    phone
        .write_at(
            Timestamp(u64::MAX / 4 + 10),
            vec![
                OperationKind::RenameTag {
                    tag: tag_op,
                    name: "Smooth jazz".into(),
                },
                OperationKind::AddTagToTrack {
                    track: track_op,
                    tag: tag_op,
                    position: tape_core::ops::Position::first(),
                },
            ],
        )
        .await
        .unwrap();
    sync(&laptop, &phone).await;
    sync(&phone, &laptop).await;

    let snapshot_laptop = snapshot(&laptop).await;
    assert_eq!(snapshot_laptop, snapshot(&phone).await);
    assert_eq!(snapshot_laptop.tags[&tag_op].name, "Smooth jazz");
    // The phone's addition was not seen by the laptop's untag.
    assert!(snapshot_laptop.tracks[&track_op].tags.contains(&tag_op));
}

#[tokio::test]
async fn append_skips_duplicates_and_refuses_what_is_not_ready() {
    let laptop = empty_catalog(LAPTOP).await;
    let phone = empty_catalog(PHONE).await;
    laptop.create_tag("a").await.unwrap();
    laptop.create_tag("b").await.unwrap();
    let operations: Vec<Operation> = laptop.operations().await.unwrap();

    assert!(matches!(
        phone.append(vec![operations[1].clone()]).await,
        Err(CatalogError::NotReady(_))
    ));
    assert!(
        phone.operations().await.unwrap().is_empty(),
        "all or nothing"
    );
    assert_eq!(phone.append(operations.clone()).await.unwrap(), 2);
    assert_eq!(phone.append(operations).await.unwrap(), 0);

    let mut invalid = laptop.operations().await.unwrap().remove(0);
    invalid.id = OpId::new(DeviceId(7), 1);
    invalid.kind = OperationKind::RegisterTag {
        name: String::new(),
    };
    assert!(matches!(
        phone.append(vec![invalid]).await,
        Err(CatalogError::InvalidOperation(..))
    ));
}

#[tokio::test]
async fn missing_operations_come_in_pages_in_causal_order() {
    let laptop = empty_catalog(LAPTOP).await;
    for i in 0..5 {
        laptop.create_tag(format!("t{i}")).await.unwrap();
    }
    let mut known = Clock::new();
    known.observe(OpId::new(LAPTOP, 2));
    let (page, more) = laptop.missing_from(&known, 2).await.unwrap();
    let ids: Vec<_> = page.iter().map(|op| op.id.sequence).collect();
    assert_eq!(ids, vec![3, 4]);
    assert!(more);
    let (page, more) = laptop.missing_from(&known, 10).await.unwrap();
    assert_eq!(page.len(), 3);
    assert!(!more);
}

#[tokio::test]
async fn reopen_finishes_a_bulk_fill_interrupted_after_an_append() {
    let source = memory_catalog(LAPTOP).await;
    source
        .register_tracks(vec![named("Karma Police", "Radiohead", "OK Computer", 9)])
        .await
        .unwrap();
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("catalog.db");
    let client = Catalog::create_empty(tape_catalog::CatalogConfig {
        db_path: path.clone(),
        device_id: LAPTOP,
        device_key: source.devices().await.unwrap()[0].key,
        device_name: "Laptop".to_owned(),
        library_id: "music".to_owned(),
        library_name: "Music".to_owned(),
    })
    .await
    .unwrap();

    let (page_committed, committed) = tokio::sync::oneshot::channel();
    tokio::select! {
        result = client.fill_bulk(async {
            client.append(source.operations().await.unwrap()).await.unwrap();
            page_committed.send(()).unwrap();
            std::future::pending::<()>().await;
        }) => panic!("bulk fill finished unexpectedly: {result:?}"),
        result = committed => result.unwrap(),
    }
    drop(client);

    let reopened = Catalog::open(path).await.unwrap();
    assert_eq!(
        reopened.clock().await.unwrap(),
        source.clock().await.unwrap()
    );
    assert_eq!(found_titles(&reopened, "karma").await, vec!["Karma Police"]);
    let albums = reopened.albums(Default::default()).await.unwrap();
    assert_eq!(albums.len(), 1);
    assert_eq!(albums[0].title, "OK Computer");
}

#[tokio::test]
async fn cancelling_a_bulk_fill_restores_durability_views_and_search_on_the_open_handle() {
    let source = memory_catalog(LAPTOP).await;
    source
        .register_tracks(vec![named("Karma Police", "Radiohead", "OK Computer", 9)])
        .await
        .unwrap();
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("catalog.db");
    let client = Catalog::create_empty(tape_catalog::CatalogConfig {
        db_path: path,
        device_id: LAPTOP,
        device_key: source.devices().await.unwrap()[0].key,
        device_name: "Laptop".to_owned(),
        library_id: "music".to_owned(),
        library_name: "Music".to_owned(),
    })
    .await
    .unwrap();
    let surviving = client.clone();

    let (page_committed, committed) = tokio::sync::oneshot::channel();
    tokio::select! {
        result = client.fill_bulk(async {
            client.append(source.operations().await.unwrap()).await.unwrap();
            page_committed.send(()).unwrap();
            std::future::pending::<()>().await;
        }) => panic!("bulk fill finished unexpectedly: {result:?}"),
        result = committed => result.unwrap(),
    }

    // Without reopening, the surviving Catalog clone must wait for finalization
    // and expose browsing views, search, and FULL synchronous durability.
    let albums = surviving.albums(Default::default()).await.unwrap();
    assert_eq!(albums.len(), 1);
    assert_eq!(albums[0].title, "OK Computer");
    assert_eq!(
        found_titles(&surviving, "karma").await,
        vec!["Karma Police"]
    );

    let mut rows = surviving
        .connection_for_tests()
        .query("PRAGMA synchronous", ())
        .await
        .unwrap();
    let sync_mode: i64 = rows.next().await.unwrap().unwrap().get(0).unwrap();
    assert_eq!(sync_mode, 2, "expected PRAGMA synchronous = FULL (2)");

    // Subsequent writes on the same handle must immediately update views and FTS.
    surviving
        .register_tracks(vec![named(
            "Paranoid Android",
            "Radiohead",
            "OK Computer",
            10,
        )])
        .await
        .unwrap();
    assert_eq!(
        found_titles(&surviving, "paranoid").await,
        vec!["Paranoid Android"]
    );
}

#[tokio::test]
async fn blob_ids_round_trip_between_views_and_operations() {
    let catalog = memory_catalog(LAPTOP).await;
    let track = catalog
        .register_tracks(vec![new_track("Song", "Album", 9)])
        .await
        .unwrap()
        .remove(0);
    let stored = catalog.track(&track).await.unwrap().unwrap();
    assert_eq!(stored.blob_id, BlobId([9; 32]));
    assert_eq!(
        catalog.tracks_with_blob(&stored.blob_id).await.unwrap(),
        vec![track]
    );
}

fn device_key(n: u8) -> ops::DeviceKey {
    let mut key = [n; 33];
    key[0] = 0x02;
    ops::DeviceKey(key)
}

#[tokio::test]
async fn members_are_added_renamed_and_removed_for_good() {
    let laptop = empty_catalog(LAPTOP).await;
    let phone = empty_catalog(PHONE).await;
    let key = device_key;

    let laptop_id = LAPTOP;
    let phone_id = PHONE;
    laptop
        .add_device(laptop_id, key(1), "Laptop")
        .await
        .unwrap();
    laptop.add_device(phone_id, key(2), "Phone").await.unwrap();
    sync(&laptop, &phone).await;
    phone
        .describe_device(phone_id, "My phone", ops::DevicePlatform::Android)
        .await
        .unwrap();
    sync(&phone, &laptop).await;

    let names: Vec<_> = laptop
        .devices()
        .await
        .unwrap()
        .into_iter()
        .map(|device| (device.id, device.name))
        .collect();
    assert_eq!(
        names,
        vec![
            (laptop_id, "Laptop".to_owned()),
            (phone_id, "My phone".to_owned())
        ]
    );

    laptop
        .initialize_discovery_secret(ops::DiscoverySecret([1; 32]))
        .await
        .unwrap();
    // Removing a device preserves the creation credential.
    assert!(
        laptop
            .initialize_discovery_secret(ops::DiscoverySecret([2; 32]))
            .await
            .is_err()
    );
    laptop.remove_device(phone_id).await.unwrap();
    // Adding the removed membership again changes nothing.
    laptop.add_device(phone_id, key(2), "Phone").await.unwrap();
    sync(&laptop, &phone).await;
    for catalog in [&laptop, &phone] {
        let devices = catalog.devices().await.unwrap();
        assert_eq!(devices.len(), 1);
        assert_eq!(devices[0].key, key(1));
        assert_eq!(catalog.removed_keys().await.unwrap(), vec![key(2)]);
        assert_eq!(
            catalog.discovery_secret().await.unwrap(),
            Some(ops::DiscoverySecret([1; 32]))
        );
    }
    assert!(matches!(
        phone
            .describe_device(phone_id, "Lost", ops::DevicePlatform::Android)
            .await,
        Err(CatalogError::NotFound(_))
    ));
    assert_eq!(snapshot(&laptop).await, snapshot(&phone).await);
}

#[tokio::test]
async fn a_device_description_wins_over_pairing_names_in_any_order() {
    // ADR 0001, DescribeDevice: the pairing names never replace it.
    let tablet = DeviceId(0x3c);
    let at = |author, timestamp, kind| Operation {
        id: OpId::new(author, 1),
        timestamp: Timestamp(timestamp),
        kind,
    };
    let add = |author, timestamp, name: &str| {
        at(
            author,
            timestamp,
            OperationKind::AddDevice {
                device: PHONE,
                key: device_key(2),
                name: name.into(),
            },
        )
    };
    let first = add(LAPTOP, 10, "Phone");
    let describe = at(
        PHONE,
        20,
        OperationKind::DescribeDevice {
            device: PHONE,
            name: "My phone".into(),
            platform: ops::DevicePlatform::Android,
        },
    );
    let later = add(tablet, 30, "Paired by tablet");

    let mut results = Vec::new();
    for order in [[&first, &describe, &later], [&first, &later, &describe]] {
        let catalog = empty_catalog(DeviceId(0x4d)).await;
        for operation in order {
            catalog.append(vec![operation.clone()]).await.unwrap();
        }
        results.push(catalog.devices().await.unwrap());
    }
    assert_eq!(results[0], results[1]);
    assert_eq!(results[0].len(), 1);
    assert_eq!(results[0][0].name, "My phone");
    assert_eq!(results[0][0].platform, Some(ops::DevicePlatform::Android));

    // A device cannot describe another one.
    let catalog = empty_catalog(DeviceId(0x4d)).await;
    let other = at(
        tablet,
        40,
        OperationKind::DescribeDevice {
            device: PHONE,
            name: "Mine".into(),
            platform: ops::DevicePlatform::Linux,
        },
    );
    assert!(matches!(
        catalog.append(vec![other]).await,
        Err(CatalogError::InvalidOperation(..))
    ));
}

#[tokio::test]
async fn a_removed_device_paired_again_is_a_member_under_a_new_id() {
    // ADR 0001, RemoveDevice: a membership ends, not a key.
    let laptop = empty_catalog(LAPTOP).await;
    let phone = empty_catalog(PHONE).await;
    let old = ops::DeviceId(0x22);
    let new = ops::DeviceId(0x23);
    laptop
        .add_device(old, device_key(2), "Phone")
        .await
        .unwrap();
    laptop.remove_device(old).await.unwrap();
    laptop
        .add_device(new, device_key(2), "Phone")
        .await
        .unwrap();
    sync(&laptop, &phone).await;
    for catalog in [&laptop, &phone] {
        let devices = catalog.devices().await.unwrap();
        assert_eq!(devices.len(), 1);
        assert_eq!((devices[0].id, devices[0].key), (new, device_key(2)));
        assert!(catalog.removed_keys().await.unwrap().is_empty());
    }
    assert_eq!(snapshot(&laptop).await, snapshot(&phone).await);
}

#[tokio::test]
async fn pairing_a_member_again_ends_its_previous_membership() {
    // ADR 0001, AddDevice: one key, one member row.
    let laptop = empty_catalog(LAPTOP).await;
    let phone = empty_catalog(PHONE).await;
    let old = ops::DeviceId(0x22);
    let new = ops::DeviceId(0x23);
    laptop
        .add_device(old, device_key(2), "Phone")
        .await
        .unwrap();
    // The joiner records the same membership: nothing to end.
    laptop
        .add_device(old, device_key(2), "Phone")
        .await
        .unwrap();
    assert_eq!(laptop.devices().await.unwrap().len(), 1);
    // Paired again: the old id ends in the same write.
    let written = laptop.operations().await.unwrap().len();
    laptop
        .add_device(new, device_key(2), "Phone")
        .await
        .unwrap();
    let operations = laptop.operations().await.unwrap();
    let kinds: Vec<_> = operations[written..]
        .iter()
        .map(|operation| operation.kind.clone())
        .filter(|kind| !matches!(kind, ops::OperationKind::Observed { .. }))
        .collect();
    assert_eq!(
        kinds,
        vec![
            ops::OperationKind::RemoveDevice { device: old },
            ops::OperationKind::AddDevice {
                device: new,
                key: device_key(2),
                name: "Phone".into()
            },
        ]
    );
    sync(&laptop, &phone).await;
    let devices = phone.devices().await.unwrap();
    assert_eq!(devices.iter().map(|d| d.id).collect::<Vec<_>>(), vec![new]);
}

#[tokio::test]
async fn pairing_a_device_listed_twice_ends_both_memberships_without_a_new_secret() {
    // Two members paired the tablet concurrently: two rows for one key.
    let laptop = empty_catalog(LAPTOP).await;
    let phone = empty_catalog(PHONE).await;
    let (a, b, c) = (
        ops::DeviceId(0x31),
        ops::DeviceId(0x32),
        ops::DeviceId(0x33),
    );
    laptop.add_device(a, device_key(3), "Tablet").await.unwrap();
    phone.add_device(b, device_key(3), "Tablet").await.unwrap();
    sync(&laptop, &phone).await;
    sync(&phone, &laptop).await;
    assert_eq!(laptop.devices().await.unwrap().len(), 2);
    laptop
        .initialize_discovery_secret(ops::DiscoverySecret([7; 32]))
        .await
        .unwrap();

    laptop.add_device(c, device_key(3), "Tablet").await.unwrap();
    let devices = laptop.devices().await.unwrap();
    assert_eq!(devices.iter().map(|d| d.id).collect::<Vec<_>>(), vec![c]);
    // The key stays a member: the secret is not replaced.
    assert_eq!(
        laptop.discovery_secret().await.unwrap(),
        Some(ops::DiscoverySecret([7; 32]))
    );
}

#[tokio::test]
async fn the_files_of_an_album_a_tag_or_the_library_are_listed_once_each() {
    use tape_catalog::{FileRole, NeededFile};

    let catalog = memory_catalog(LAPTOP).await;
    let tracks = catalog
        .register_tracks(vec![
            new_track("One More Time", "Discovery", 1),
            new_track("Aerodynamic", "Discovery", 2),
            new_track("Da Funk", "Homework", 3),
        ])
        .await
        .unwrap();
    // Both Discovery tracks share a cover.
    let cover = ops::BlobId([9; 32]);
    catalog
        .set_cover_arts(vec![
            (tracks[0].clone(), cover, 700),
            (tracks[1].clone(), cover, 700),
        ])
        .await
        .unwrap();
    let tag = catalog.create_tag("favourites").await.unwrap();
    catalog.add_tag_to_tracks(&tag, &tracks[2..]).await.unwrap();

    let listed = |files: Vec<NeededFile>| -> Vec<(BlobId, FileRole, u64)> {
        files
            .into_iter()
            .map(|file| (file.blob_id, file.role, file.size_bytes))
            .collect()
    };
    let blob = |n: u8| -> BlobId { BlobId([n; 32]) };
    let discovery = catalog
        .tracks(TrackQuery::new())
        .await
        .unwrap()
        .into_iter()
        .find(|track| track.album.as_deref() == Some("Discovery"))
        .map(|track| track.album_id)
        .unwrap();
    // The album: its audio, then the cover once.
    let mut album = listed(catalog.files(TrackFilter::album(discovery)).await.unwrap());
    album[..2].sort_by_key(|a| a.0);
    assert_eq!(
        album,
        [
            (blob(1), FileRole::Audio, 4_000),
            (blob(2), FileRole::Audio, 4_000),
            (blob(9), FileRole::Cover, 700)
        ]
    );
    // The tag.
    assert_eq!(
        listed(
            catalog
                .files(TrackFilter::has_tag(tag.clone()))
                .await
                .unwrap()
        ),
        [(blob(3), FileRole::Audio, 4_000)]
    );
    // A track without a cover of its own shows its album's: it comes with
    // it.
    let homework = catalog
        .register_tracks(vec![new_track("Around The World", "Homework", 4)])
        .await
        .unwrap();
    let covered = ops::BlobId([8; 32]);
    catalog
        .set_cover_arts(vec![(homework[0].clone(), covered, 600)])
        .await
        .unwrap();
    assert_eq!(
        listed(catalog.files(TrackFilter::has_tag(tag)).await.unwrap()),
        [
            (blob(3), FileRole::Audio, 4_000),
            (blob(8), FileRole::Cover, 600)
        ]
    );
    // The whole library.
    assert_eq!(catalog.files(TrackFilter::All).await.unwrap().len(), 6);
    // Its covers, each once, a disc's own included: the second Discovery
    // track gets one of its own.
    catalog
        .set_cover_arts(vec![(tracks[1].clone(), blob(7), 500)])
        .await
        .unwrap();
    let mut covers = listed(catalog.covers().await.unwrap());
    covers.sort_by_key(|cover| cover.0);
    assert_eq!(
        covers,
        [
            (blob(7), FileRole::Cover, 500),
            (blob(8), FileRole::Cover, 600),
            (blob(9), FileRole::Cover, 700)
        ]
    );
    // What it uses among some blobs: audio and covers, not the others.
    let used = catalog
        .used_among(&[blob(1), blob(9), blob(42)])
        .await
        .unwrap();
    assert_eq!(used, [blob(1), blob(9)].into_iter().collect());
}

#[tokio::test]
async fn a_catalog_starts_with_its_own_membership_and_keeps_knowing_it() {
    let dir = tempfile::tempdir().unwrap();
    let config = common::config(LAPTOP, dir.path().join("library.db"));
    let laptop = Catalog::create(config.clone()).await.unwrap();
    let first = laptop.operations().await.unwrap().remove(0);
    assert_eq!(
        first.kind,
        OperationKind::AddDevice {
            device: LAPTOP,
            key: common::own_key(LAPTOP),
            name: config.device_name.clone(),
        }
    );
    // The member that paired it writes the same membership: one row.
    let phone = memory_catalog(PHONE).await;
    phone
        .add_device(LAPTOP, common::own_key(LAPTOP), "Laptop")
        .await
        .unwrap();
    sync(&phone, &laptop).await;
    let ids: Vec<_> = laptop
        .devices()
        .await
        .unwrap()
        .into_iter()
        .map(|device| device.id)
        .collect();
    assert_eq!(ids.iter().filter(|id| **id == LAPTOP).count(), 1);
    // Removed, rebuilt, reopened: it still knows which device it is.
    phone.remove_device(LAPTOP).await.unwrap();
    sync(&phone, &laptop).await;
    assert!(
        laptop
            .devices()
            .await
            .unwrap()
            .iter()
            .all(|device| device.id != LAPTOP)
    );
    laptop.rebuild().await.unwrap();
    drop(laptop);
    let reopened = Catalog::open(config.db_path).await.unwrap();
    assert_eq!(reopened.device_id(), LAPTOP);
}

#[tokio::test]
async fn artists_sort_by_their_lower_case_unicode_names() {
    let catalog = memory_catalog(LAPTOP).await;
    let artists = ["Éclair", "ébène", "\tZed", "alpha"];
    let tracks = catalog
        .register_tracks(
            artists
                .iter()
                .enumerate()
                .map(|(i, artist)| NewTrack {
                    artist: artist.to_string(),
                    ..new_track(artist, &format!("Album {i}"), i as u8 + 1)
                })
                .collect(),
        )
        .await
        .unwrap();
    let orders = |catalog: Catalog| async move {
        let listed: Vec<String> = catalog
            .artists(tape_core::ArtistQuery::new())
            .await
            .unwrap()
            .into_iter()
            .map(|artist| artist.name)
            .collect();
        let by_track: Vec<String> = catalog
            .tracks(TrackQuery::new().sort([tape_core::TrackSort::Artist]))
            .await
            .unwrap()
            .into_iter()
            .map(|track| track.artist)
            .collect();
        let mut by_album = AlbumGroupQuery::new();
        by_album.sort = vec![tape_core::AlbumSortOrder::new(
            tape_core::AlbumSort::Artist,
            true,
        )];
        let by_album: Vec<String> = catalog
            .album_groups(by_album)
            .await
            .unwrap()
            .into_iter()
            .filter_map(|album| album.artist_name)
            .collect();
        // Every album has its own artist: reversed, the same order.
        let mut by_album_down = AlbumGroupQuery::new();
        by_album_down.sort = vec![tape_core::AlbumSortOrder::new(
            tape_core::AlbumSort::Artist,
            false,
        )];
        let mut by_album_down: Vec<String> = catalog
            .album_groups(by_album_down)
            .await
            .unwrap()
            .into_iter()
            .filter_map(|album| album.artist_name)
            .collect();
        by_album_down.reverse();
        assert_eq!(listed, by_track);
        assert_eq!(listed, by_album);
        assert_eq!(listed, by_album_down);
        listed
    };
    // Lower case before comparing, accents included; spaces around ignored.
    assert_eq!(
        orders(catalog.clone()).await,
        vec!["alpha", "\tZed", "ébène", "Éclair"]
    );
    // An edit sorts by the new name.
    catalog
        .set_track_field(&tracks[3], TrackValue::Artist("Ångström".into()))
        .await
        .unwrap();
    assert_eq!(
        orders(catalog.clone()).await,
        vec!["\tZed", "Ångström", "ébène", "Éclair"]
    );
    // Albums sort by their album artist, set or cleared.
    let album_artists = |catalog: Catalog| async move {
        let mut by_artist = AlbumGroupQuery::new();
        by_artist.sort = vec![tape_core::AlbumSortOrder::new(
            tape_core::AlbumSort::Artist,
            true,
        )];
        catalog
            .album_groups(by_artist)
            .await
            .unwrap()
            .into_iter()
            .filter_map(|album| album.artist_name)
            .collect::<Vec<_>>()
    };
    catalog
        .set_track_field(&tracks[2], TrackValue::AlbumArtist("Été".into()))
        .await
        .unwrap();
    assert_eq!(
        album_artists(catalog.clone()).await,
        vec!["Ångström", "ébène", "Éclair", "Été"]
    );
    catalog
        .clear_track_field(&tracks[2], ops::TrackField::AlbumArtist)
        .await
        .unwrap();
    assert_eq!(
        album_artists(catalog).await,
        vec!["\tZed", "Ångström", "ébène", "Éclair"]
    );
}

/// Every column of a member's row, removed or not.
async fn device_rows(catalog: &Catalog) -> Vec<String> {
    let mut rows = catalog
        .connection_for_tests()
        .query(
            "SELECT id, key, name, name_v, removed, platform FROM devices ORDER BY id",
            (),
        )
        .await
        .unwrap();
    let mut lines = Vec::new();
    while let Some(row) = rows.next().await.unwrap() {
        lines.push(
            (0..6)
                .map(|i| format!("{:?}", row.get_value(i).unwrap()))
                .collect::<Vec<_>>()
                .join(" | "),
        );
    }
    lines
}

#[tokio::test]
async fn a_member_renamed_while_removed_ends_the_same_everywhere() {
    let laptop = empty_catalog(LAPTOP).await;
    let phone = empty_catalog(PHONE).await;
    let member = PHONE;
    laptop
        .add_device(member, device_key(3), "Old")
        .await
        .unwrap();
    sync(&laptop, &phone).await;
    // Concurrently: the phone renames it, the laptop removes it.
    phone
        .describe_device(member, "New", ops::DevicePlatform::Ios)
        .await
        .unwrap();
    laptop.remove_device(member).await.unwrap();
    // Each applies the other's in the opposite order.
    sync(&phone, &laptop).await;
    sync(&laptop, &phone).await;
    assert_eq!(device_rows(&laptop).await, device_rows(&phone).await);
    assert!(laptop.devices().await.unwrap().is_empty());
}

/// ADR 0001: each `RecordPlay` is one `plays` row, none
/// is kept for a deleted track whatever the order, a play intent keeps the
/// latest time per source, and a deleted tag keeps no intent.
#[tokio::test]
async fn plays_and_play_intents_follow_the_log() {
    use ops::PlaySource;
    let a = memory_catalog(LAPTOP).await;
    let b = empty_catalog(PHONE).await;
    let track = a
        .register_tracks(vec![new_track("Da Funk", "Homework", 3)])
        .await
        .unwrap()
        .remove(0);
    let gone = a
        .register_tracks(vec![new_track("Aerodynamic", "Discovery", 4)])
        .await
        .unwrap()
        .remove(0);
    let tag = a.create_tag("Evening").await.unwrap();
    sync(&a, &b).await;
    assert!(snapshot(&a).await.plays.is_empty());
    a.record_play(&track, 0, 5).await.unwrap();
    a.record_play(&track, 2, 0).await.unwrap();
    a.record_play(&gone, 1, 0).await.unwrap();
    let plays = snapshot(&a).await.plays;
    assert_eq!(plays.len(), 3);
    let key = ops::TrackId::try_from(&track).unwrap();
    let mine: Vec<_> = plays.values().filter(|play| play.track == key).collect();
    assert_eq!(mine.len(), 2);
    assert!(mine.iter().all(|play| play.device == LAPTOP));
    assert_eq!(mine.iter().map(|play| play.listens).sum::<u32>(), 2);
    assert_eq!(mine.iter().map(|play| play.seconds).sum::<u32>(), 5);
    assert_eq!(a.track(&track).await.unwrap().unwrap().listen_count, 2);
    // Deleted on one device while the other listens to it, then each applies
    // the other's operation in the opposite order.
    sync(&a, &b).await;
    b.record_play(&gone, 1, 0).await.unwrap();
    a.delete_track(&gone).await.unwrap();
    assert_eq!(snapshot(&a).await.plays.len(), 2);

    let album = PlaySource::Album(tape_core::AlbumId("Daft Punk\0Homework".into()));
    let op_tag = ops::TagId::try_from(&tag).unwrap();
    a.record_play_intent(album.clone()).await.unwrap();
    a.record_play_intent(album).await.unwrap();
    a.record_play_intent(PlaySource::Tag(op_tag)).await.unwrap();
    assert_eq!(snapshot(&a).await.play_intents.len(), 2);
    // Written concurrently with the deletion of the tag: no row either way.
    sync(&a, &b).await;
    b.record_play_intent(PlaySource::Tag(op_tag)).await.unwrap();
    a.delete_tag(&tag).await.unwrap();
    assert_eq!(snapshot(&a).await.play_intents.len(), 1);
    assert!(matches!(
        a.record_play_intent(PlaySource::Tag(op_tag)).await,
        Err(CatalogError::NotFound(_))
    ));
    sync(&a, &b).await;
    sync(&b, &a).await;
    let expected = snapshot(&a).await;
    assert_eq!(expected.play_intents.len(), 1);
    assert_eq!(expected.plays.len(), 2);
    assert_eq!(snapshot(&b).await, expected);
    a.rebuild().await.unwrap();
    assert_eq!(snapshot(&a).await, expected);
}

#[tokio::test]
async fn recent_play_intents_are_the_live_ones_newest_first() {
    use ops::PlaySource;
    let catalog = memory_catalog(LAPTOP).await;
    catalog
        .register_tracks(vec![new_track("Da Funk", "Homework", 3)])
        .await
        .unwrap();
    let album = catalog.albums(tape_core::AlbumQuery::new()).await.unwrap()[0]
        .id
        .clone();
    let artist = catalog
        .artists(tape_core::ArtistQuery::new())
        .await
        .unwrap()[0]
        .id
        .clone();
    let tag = catalog.create_tag("Evening").await.unwrap();
    let gone = catalog.create_tag("Gone").await.unwrap();
    let renamed = tape_core::AlbumId("Daft Punk\0Old title".into());
    let intent = |source| OperationKind::RecordPlayIntent { source };
    // Far ahead of the wall clock, in the order of the writes.
    const BASE: u64 = u64::MAX / 4;
    let at = |time, kind| catalog.write_at(Timestamp(BASE + time), vec![kind]);
    let tag_op = ops::TagId::try_from(&tag).unwrap();
    let gone_op = ops::TagId::try_from(&gone).unwrap();
    at(100, intent(PlaySource::Album(album.clone())))
        .await
        .unwrap();
    at(200, intent(PlaySource::Artist(artist.clone())))
        .await
        .unwrap();
    at(300, intent(PlaySource::Album(renamed))).await.unwrap();
    at(400, intent(PlaySource::Tag(tag_op))).await.unwrap();
    at(500, intent(PlaySource::Tag(gone_op))).await.unwrap();
    at(600, OperationKind::DeleteTag { tag: gone_op })
        .await
        .unwrap();

    let recent = catalog.recent_play_intents(10).await.unwrap();
    let time = |time| (BASE + time) as i64;
    assert_eq!(
        recent,
        [
            (PlaySource::Tag(tag_op), time(400)),
            (PlaySource::Artist(artist), time(200)),
            (PlaySource::Album(album), time(100)),
        ]
    );
    assert_eq!(catalog.recent_play_intents(2).await.unwrap(), recent[..2]);
}

#[tokio::test]
async fn recent_albums_are_the_last_imported_first() {
    let catalog = memory_catalog(LAPTOP).await;
    // Far ahead of the wall clock, one album a second.
    for (second, album) in ["First", "Second", "Third"].into_iter().enumerate() {
        let track = OperationKind::RegisterTrack(new_track("Song", album, second as u8));
        let time = Timestamp(u64::MAX / 4 + 1_000 * second as u64);
        catalog.write_at(time, vec![track]).await.unwrap();
    }
    let titles = |albums: Vec<(tape_core::AlbumGroup, i64)>| -> Vec<(String, i64)> {
        albums
            .into_iter()
            .map(|(album, added)| (album.title, added))
            .collect()
    };
    let recent = titles(catalog.recent_albums(10).await.unwrap());
    let order: Vec<_> = recent.iter().map(|(title, _)| title.as_str()).collect();
    assert_eq!(order, ["Third", "Second", "First"]);
    assert!(recent[0].1 > recent[1].1 && recent[1].1 > recent[2].1);
    assert_eq!(titles(catalog.recent_albums(1).await.unwrap()), recent[..1]);
}

#[tokio::test]
async fn forgotten_albums_are_the_much_listened_and_not_lately_ones() {
    let catalog = memory_catalog(LAPTOP).await;
    // Far ahead of the wall clock. (album, listens, when), in the order of
    // the writes; the cut is at 1_000_000.
    const BASE: u64 = u64::MAX / 4;
    let plays = [
        ("Loved", 12, BASE + 100),
        ("Favourite", 20, BASE + 200),
        ("Seldom", 3, BASE + 300),
        ("Long", 15, BASE + 400),
        ("Recent", 30, BASE + 2_000_000),
    ];
    let tracks = plays
        .iter()
        .enumerate()
        .map(|(blob, (album, ..))| new_track("Song", album, blob as u8))
        .collect();
    let ids = catalog.register_tracks(tracks).await.unwrap();
    // A second track: the 15 listens of "Long" are less than ten plays of
    // the album.
    catalog
        .register_tracks(vec![new_track("Other song", "Long", 10)])
        .await
        .unwrap();
    for (id, (_, count, time)) in ids.iter().zip(plays) {
        let track = ops::TrackId::try_from(id).unwrap();
        let listen = OperationKind::RecordPlay {
            track,
            listens: count,
            seconds: 0,
        };
        catalog
            .write_at(Timestamp(time), vec![listen])
            .await
            .unwrap();
    }
    let cut = (BASE + 1_000_000) as i64;
    let forgotten = catalog.forgotten_albums(cut, 10, 10).await.unwrap();
    let found: Vec<_> = forgotten
        .iter()
        .map(|(album, last)| (album.title.as_str(), *last))
        .collect();
    let last = |offset| (BASE + offset) as i64;
    assert_eq!(found, [("Favourite", last(200)), ("Loved", last(100))]);
    let limited = catalog.forgotten_albums(cut, 10, 1).await.unwrap();
    assert_eq!(limited.len(), 1);
}

/// ADR 0006: an imported track carries its cover inline on `RegisterTrack`.
#[tokio::test]
async fn imported_tracks_are_written_with_their_covers() {
    let catalog = memory_catalog(LAPTOP).await;
    let cover = BlobId([9; 32]);
    let tracks = catalog
        .register_tracks(vec![
            NewTrack {
                cover: Some(ops::Cover {
                    blob: cover,
                    size: 300,
                }),
                ..new_track("One More Time", "Discovery", 1)
            },
            new_track("Da Funk", "Homework", 3),
        ])
        .await
        .unwrap();
    assert_eq!(tracks.len(), 2);

    let first = catalog.track(&tracks[0]).await.unwrap().unwrap();
    assert_eq!(first.title, "One More Time");
    assert_eq!(first.cover_art, Some(cover));
    assert_eq!(first.cover_art_size_bytes, Some(300));
    let second = catalog.track(&tracks[1]).await.unwrap().unwrap();
    assert_eq!(second.title, "Da Funk");
    assert_eq!(second.cover_art, None);

    // Reopened (rebuilt from the log), the same.
    let rebuilt = snapshot(&catalog).await;
    catalog.rebuild().await.unwrap();
    assert_eq!(snapshot(&catalog).await, rebuilt);
}

/// Astra's re-check: a batch written after learning operations from
/// another device starts with an `Observed`, followed by one `RegisterTrack`
/// (with its inline cover) per track. A batch failing on its last track
/// writes nothing, publishes nothing, and the next write goes on from the
/// same sequence.
#[tokio::test]
async fn imported_tracks_and_covers_after_an_observed_or_a_failure() {
    let laptop = empty_catalog(LAPTOP).await;
    let phone = empty_catalog(PHONE).await;
    phone.create_tag("from the phone").await.unwrap();
    sync(&phone, &laptop).await;

    let cover = BlobId([9; 32]);
    let mut events = laptop.subscribe_operations();
    let tracks = laptop
        .register_tracks(vec![
            NewTrack {
                cover: Some(ops::Cover {
                    blob: cover,
                    size: 300,
                }),
                ..new_track("One", "Album", 1)
            },
            NewTrack {
                cover: Some(ops::Cover {
                    blob: cover,
                    size: 300,
                }),
                ..new_track("Two", "Album", 2)
            },
        ])
        .await
        .unwrap();
    let mut kinds = Vec::new();
    while let Ok(event) = events.try_recv() {
        kinds.push(event.operation.kind);
    }
    assert!(matches!(kinds[0], OperationKind::Observed { .. }));
    assert_eq!(kinds.len(), 3);
    for (track, title) in tracks.iter().zip(["One", "Two"]) {
        let track = laptop.track(track).await.unwrap().unwrap();
        assert_eq!(track.title, title);
        assert_eq!(track.cover_art, Some(cover));
    }

    let before = snapshot(&laptop).await;
    let clock = laptop.clock().await.unwrap();
    let mut empty_title = new_track("", "Album", 4);
    empty_title.title.clear();
    let failed = laptop
        .register_tracks(vec![
            NewTrack {
                cover: Some(ops::Cover {
                    blob: cover,
                    size: 300,
                }),
                ..new_track("Three", "Album", 3)
            },
            empty_title,
        ])
        .await;
    assert!(failed.is_err());
    assert_eq!(snapshot(&laptop).await, before);
    assert_eq!(laptop.clock().await.unwrap(), clock);
    assert!(events.try_recv().is_err(), "a failed batch published");

    // The next write takes the sequence the failed batch did not use.
    let next = laptop
        .register_tracks(vec![new_track("Three", "Album", 3)])
        .await
        .unwrap();
    let ops::TrackId(id) = ops::TrackId::try_from(&next[0]).unwrap();
    assert_eq!(id.sequence, clock.get(LAPTOP) + 1);
}

fn blob(n: u8) -> BlobId {
    BlobId([n; 32])
}

/// Whether each track of `catalog` is `local`, in the order of `tracks`.
async fn locals(catalog: &Catalog, tracks: &[tape_core::TrackId]) -> Vec<bool> {
    let all = availability(catalog).await;
    tracks
        .iter()
        .map(|track| all[&ops::TrackId::try_from(track).unwrap()])
        .collect()
}

#[tokio::test]
async fn own_reports_make_every_track_with_the_blob_local() {
    let laptop = memory_catalog(LAPTOP).await;
    let tracks = laptop
        .register_tracks(vec![
            new_track("One", "Album", 1),
            new_track("Same file", "Other", 1),
            new_track("Two", "Album", 2),
        ])
        .await
        .unwrap();
    assert_eq!(locals(&laptop, &tracks).await, [false, false, false]);

    laptop.acquired_files(vec![blob(1)]).await.unwrap();
    assert_eq!(locals(&laptop, &tracks).await, [true, true, false]);

    laptop.released_file(&blob(1)).await.unwrap();
    assert_eq!(locals(&laptop, &tracks).await, [false, false, false]);
}

#[tokio::test]
async fn acquiring_nothing_writes_nothing() {
    let laptop = memory_catalog(LAPTOP).await;
    let clock = laptop.clock().await.unwrap();
    laptop.acquired_files(Vec::new()).await.unwrap();
    assert_eq!(laptop.clock().await.unwrap(), clock);

    laptop.acquired_files(vec![blob(1), blob(2)]).await.unwrap();
    assert_eq!(
        laptop.clock().await.unwrap().get(LAPTOP),
        clock.get(LAPTOP) + 2
    );
}

#[tokio::test]
async fn another_devices_report_does_not_change_availability() {
    let laptop = memory_catalog(LAPTOP).await;
    let phone = memory_catalog(PHONE).await;
    let tracks = laptop
        .register_tracks(vec![new_track("One", "Album", 1)])
        .await
        .unwrap();
    phone.acquired_files(vec![blob(1)]).await.unwrap();
    sync(&laptop, &phone).await;
    sync(&phone, &laptop).await;

    assert_eq!(locals(&laptop, &tracks).await, [false]);
    // The phone reported the file itself, so it is local there.
    assert_eq!(locals(&phone, &tracks).await, [true]);
    let holders = laptop.file_holders(&blob(1)).await.unwrap();
    assert_eq!(holders.len(), 1);
    assert_eq!(holders[0].id, PHONE);
}

#[tokio::test]
async fn a_track_registered_by_another_device_is_local_in_either_arrival_order() {
    // The report arrives before the track.
    let laptop = memory_catalog(LAPTOP).await;
    let phone = memory_catalog(PHONE).await;
    laptop.acquired_files(vec![blob(1)]).await.unwrap();
    let tracks = phone
        .register_tracks(vec![new_track("One", "Album", 1)])
        .await
        .unwrap();
    sync(&phone, &laptop).await;
    assert_eq!(locals(&laptop, &tracks).await, [true]);

    // The track arrives before the report.
    let laptop = memory_catalog(LAPTOP).await;
    let phone = memory_catalog(PHONE).await;
    let tracks = phone
        .register_tracks(vec![new_track("One", "Album", 1)])
        .await
        .unwrap();
    sync(&phone, &laptop).await;
    assert_eq!(locals(&laptop, &tracks).await, [false]);
    laptop.acquired_files(vec![blob(1)]).await.unwrap();
    assert_eq!(locals(&laptop, &tracks).await, [true]);
}

#[tokio::test]
async fn unreported_blobs_are_the_remote_ones_once_each() {
    let laptop = memory_catalog(LAPTOP).await;
    assert!(laptop.unreported_blobs().await.unwrap().is_empty());
    laptop
        .register_tracks(vec![
            new_track("One", "Album", 1),
            new_track("Same file", "Other", 1),
            new_track("Two", "Album", 2),
            new_track("Three", "Album", 3),
        ])
        .await
        .unwrap();
    assert_eq!(
        laptop.unreported_blobs().await.unwrap(),
        vec![blob(1), blob(2), blob(3)]
    );

    laptop.acquired_files(vec![blob(2)]).await.unwrap();
    assert_eq!(
        laptop.unreported_blobs().await.unwrap(),
        vec![blob(1), blob(3)]
    );

    // Among some blobs: the unreported ones, whatever else is asked.
    assert_eq!(
        laptop
            .unreported_among(&[blob(1), blob(2), blob(9)])
            .await
            .unwrap(),
        vec![blob(1)]
    );
    assert!(laptop.unreported_among(&[]).await.unwrap().is_empty());
}

#[tokio::test]
async fn removal_counts_protect_audio_shared_with_a_tagged_track_outside_the_scope() {
    use tape_catalog::RemovalCounts;

    let laptop = memory_catalog(LAPTOP).await;
    let phone = memory_catalog(PHONE).await;
    let tracks = laptop
        .register_tracks(vec![
            new_track("Tagged", "Other", 1),
            new_track("Shares tagged audio", "Album", 1),
            new_track("Last copy", "Album", 2),
            new_track("Shares last copy", "Album", 2),
            new_track("On both devices", "Album", 3),
            new_track("Not local", "Album", 4),
        ])
        .await
        .unwrap();
    let tag = laptop.create_tag("Keep").await.unwrap();
    laptop.add_tag_to_tracks(&tag, &tracks[..1]).await.unwrap();
    laptop
        .acquired_files(vec![blob(1), blob(2), blob(3)])
        .await
        .unwrap();
    phone.acquired_files(vec![blob(3), blob(4)]).await.unwrap();
    sync(&phone, &laptop).await;
    let album = laptop.track(&tracks[1]).await.unwrap().unwrap().album_id;
    let scope = TrackFilter::album(album);
    assert_eq!(
        laptop.removal_counts(&scope, None, None).await.unwrap(),
        RemovalCounts {
            scope_tracks: 5,
            tracks: 4,
            bytes: 12_000,
            last_copies: 3,
            ..Default::default()
        }
    );
    assert_eq!(
        laptop
            .removal_counts(&scope, Some(&TrackFilter::has_tag(tag.clone())), None)
            .await
            .unwrap(),
        RemovalCounts {
            scope_tracks: 5,
            tracks: 3,
            bytes: 8_000,
            last_copies: 2,
            auto_kept: 1,
            playing: false,
        }
    );
    assert_eq!(
        laptop
            .removal_counts(&scope, Some(&TrackFilter::has_tag(tag)), Some(&tracks[2]))
            .await
            .unwrap(),
        RemovalCounts {
            scope_tracks: 5,
            tracks: 1,
            bytes: 4_000,
            last_copies: 0,
            auto_kept: 1,
            playing: true,
        }
    );
}

#[tokio::test]
async fn collections_count_their_files_here_and_being_downloaded() {
    use tape_catalog::CollectionFiles;
    use tape_core::{AlbumId, TagId};

    let laptop = memory_catalog(LAPTOP).await;
    let phone = memory_catalog(PHONE).await;
    let tracks = laptop
        .register_tracks(vec![
            new_track("One", "Album", 1),   // here
            new_track("Two", "Album", 2),   // being downloaded
            new_track("Three", "Album", 3), // elsewhere
            new_track("Four", "Other", 4),  // here, and on the phone
        ])
        .await
        .unwrap();
    laptop.acquired_files(vec![blob(1), blob(4)]).await.unwrap();
    // A blob no track uses counts for nothing.
    laptop.set_downloading(&[blob(2), blob(9)]).await.unwrap();
    let tag = laptop.create_tag("Mix").await.unwrap();
    laptop
        .add_tag_to_tracks(&tag, &[tracks[0].clone(), tracks[2].clone()])
        .await
        .unwrap();
    let album_of = |track: usize| {
        let laptop = laptop.clone();
        let track = tracks[track].clone();
        async move { laptop.track(&track).await.unwrap().unwrap().album_id }
    };
    let (album, other) = (album_of(0).await, album_of(3).await);
    let files = |tracks, local, downloading| CollectionFiles {
        tracks,
        local,
        downloading,
        pending: 0,
        bytes: u64::from(tracks) * 4_000,
        local_bytes: u64::from(local) * 4_000,
    };

    let albums = laptop
        .album_files(&[album.clone(), other.clone(), AlbumId("none".into())])
        .await
        .unwrap();
    assert_eq!(albums.len(), 2);
    assert_eq!(albums[&album], files(3, 1, 1));
    assert_eq!(albums[&other], files(1, 1, 0));
    let artist = ArtistId("artist:Daft Punk".into());
    let artists = laptop
        .artist_files(std::slice::from_ref(&artist))
        .await
        .unwrap();
    assert_eq!(artists[&artist], files(4, 2, 1));
    let tags = laptop
        .tag_files(&[tag.clone(), TagId("tag:none".into())])
        .await
        .unwrap();
    assert_eq!(tags.len(), 1);
    assert_eq!(tags[&tag], files(2, 1, 0));
    assert_eq!(
        laptop.collection_files(&TrackFilter::All).await.unwrap(),
        files(4, 2, 1)
    );

    // One download ends, another begins.
    laptop.mark_downloading(&blob(2), false).await.unwrap();
    laptop.mark_downloading(&blob(3), true).await.unwrap();
    // Asked twice: no harm.
    laptop.mark_downloading(&blob(3), true).await.unwrap();
    let in_album = TrackFilter::album(album.clone());
    assert_eq!(
        laptop.collection_files(&in_album).await.unwrap(),
        files(3, 1, 1)
    );
    // What is neither here nor coming: "Two".
    assert_eq!(laptop.to_download(&in_album).await.unwrap(), (1, 4_000));
    // Marking it pending counts it as pending and excludes it from `to_download`.
    laptop
        .mark_pending_downloads(&[blob(2)], true)
        .await
        .unwrap();
    assert_eq!(
        laptop.collection_files(&in_album).await.unwrap(),
        CollectionFiles {
            pending: 1,
            ..files(3, 1, 1)
        }
    );
    assert_eq!(laptop.to_download(&in_album).await.unwrap(), (0, 0));
    laptop
        .mark_pending_downloads(&[blob(2)], false)
        .await
        .unwrap();
    assert_eq!(laptop.to_download(&in_album).await.unwrap(), (1, 4_000));

    // What is on this device, the largest first; only collections with
    // files here.
    use tape_catalog::CollectionKind;
    let stored = |kind| {
        let laptop = laptop.clone();
        async move {
            let found = laptop.stored_collections(kind).await.unwrap();
            found
                .into_iter()
                .map(|c| (c.id, c.name, c.files))
                .collect::<Vec<_>>()
        }
    };
    assert_eq!(
        stored(CollectionKind::Album).await,
        [
            (album.0.clone(), "Album".to_owned(), files(3, 1, 1)),
            (other.0.clone(), "Other".to_owned(), files(1, 1, 0)),
        ]
    );
    assert_eq!(
        stored(CollectionKind::Artist).await,
        [(artist.0.clone(), "Daft Punk".to_owned(), files(4, 2, 1))]
    );
    assert_eq!(
        stored(CollectionKind::Tag).await,
        // "Three" is being downloaded now.
        [(tag.0.clone(), "Mix".to_owned(), files(2, 1, 1))]
    );

    // The phone has "Four" too: only "One" has its last copy here.
    phone.acquired_files(vec![blob(4)]).await.unwrap();
    sync(&phone, &laptop).await;
    let holders = laptop
        .file_holders_among(&[blob(1), blob(4)])
        .await
        .unwrap();
    assert_eq!(holders[&blob(1)].len(), 1);
    assert_eq!(holders[&blob(1)][0].id, LAPTOP);
    assert_eq!(holders[&blob(4)].len(), 2);
    assert!(holders[&blob(4)].iter().any(|device| device.id == PHONE));

    // Titles, for the files the downloads show.
    let titles = tokio::time::timeout(
        std::time::Duration::from_secs(5),
        laptop.file_titles(&[blob(1), blob(9)]),
    )
    .await
    .expect("file_titles hangs")
    .unwrap();
    assert_eq!(titles.len(), 1);
    assert_eq!(titles[&blob(1)], "One");

    // Not the log's: a rebuild keeps it; setting it again replaces it.
    laptop.rebuild().await.unwrap();
    assert_eq!(
        laptop.collection_files(&in_album).await.unwrap(),
        files(3, 1, 1)
    );
    laptop.set_downloading(&[]).await.unwrap();
    assert_eq!(
        laptop.collection_files(&in_album).await.unwrap(),
        files(3, 1, 0)
    );

    // The audio files to fetch: each blob once, with its size, in the
    // blobs' order, those here or being downloaded left out.
    let wanted = |filter: TrackFilter| {
        let laptop = laptop.clone();
        async move {
            let files = laptop.audio_to_download(&filter).await.unwrap();
            files
                .into_iter()
                .map(|file| (file.blob_id, file.size_bytes))
                .collect::<Vec<_>>()
        }
    };
    assert_eq!(
        wanted(TrackFilter::All).await,
        [(blob(2), 4_000), (blob(3), 4_000)]
    );
    laptop.mark_downloading(&blob(2), true).await.unwrap();
    assert_eq!(wanted(TrackFilter::All).await, [(blob(3), 4_000)]);
    // The tag holds "One" (here) and "Three".
    let tagged = TrackFilter::has_any_tag(vec![tag.clone(), TagId("tag:none".into())]);
    assert_eq!(wanted(tagged).await, [(blob(3), 4_000)]);
    assert!(wanted(TrackFilter::has_any_tag(vec![])).await.is_empty());
    assert!(
        wanted(TrackFilter::has_any_tag(vec![TagId("tag:none".into())]))
            .await
            .is_empty()
    );
}

#[tokio::test]
async fn file_holders_are_the_members_that_reported_the_file() {
    let laptop = memory_catalog(LAPTOP).await;
    let phone = memory_catalog(PHONE).await;
    assert!(laptop.file_holders(&blob(1)).await.unwrap().is_empty());

    laptop.acquired_files(vec![blob(1)]).await.unwrap();
    phone.acquired_files(vec![blob(1), blob(2)]).await.unwrap();
    sync(&phone, &laptop).await;
    let ids = |holders: Vec<tape_catalog::Device>| -> Vec<DeviceId> {
        let mut ids: Vec<_> = holders.into_iter().map(|device| device.id).collect();
        ids.sort();
        ids
    };
    assert_eq!(
        ids(laptop.file_holders(&blob(1)).await.unwrap()),
        vec![LAPTOP, PHONE]
    );
    assert_eq!(
        ids(laptop.file_holders(&blob(2)).await.unwrap()),
        vec![PHONE]
    );

    // The phone leaves: its reports stay stored but are not shown.
    laptop.remove_device(PHONE).await.unwrap();
    assert_eq!(
        ids(laptop.file_holders(&blob(1)).await.unwrap()),
        vec![LAPTOP]
    );
    assert!(laptop.file_holders(&blob(2)).await.unwrap().is_empty());

    laptop.released_file(&blob(1)).await.unwrap();
    assert!(laptop.file_holders(&blob(1)).await.unwrap().is_empty());
}

#[tokio::test]
async fn download_sources_are_the_other_members_with_files_to_download() {
    use tape_core::AlbumId;

    let laptop = memory_catalog(LAPTOP).await;
    let phone = memory_catalog(PHONE).await;
    let tracks = laptop
        .register_tracks(vec![
            new_track("One", "Album", 1),   // here and on the phone
            new_track("Two", "Album", 2),   // on the phone
            new_track("Three", "Other", 3), // nowhere
        ])
        .await
        .unwrap();
    laptop.acquired_files(vec![blob(1)]).await.unwrap();
    phone
        .describe_device(PHONE, "My phone", ops::DevicePlatform::Android)
        .await
        .unwrap();
    phone.acquired_files(vec![blob(1), blob(2)]).await.unwrap();
    sync(&phone, &laptop).await;
    let album = |track: usize| {
        let laptop = laptop.clone();
        let track = tracks[track].clone();
        async move { TrackFilter::album(laptop.track(&track).await.unwrap().unwrap().album_id) }
    };
    let (in_album, in_other) = (album(0).await, album(2).await);
    let sources = |filter: TrackFilter| {
        let laptop = laptop.clone();
        async move { laptop.download_sources(&filter).await.unwrap() }
    };

    assert_eq!(sources(in_album.clone()).await, ["My phone"]);
    assert_eq!(sources(TrackFilter::All).await, ["My phone"]);
    // Nobody reported "Three".
    assert!(sources(in_other).await.is_empty());
    assert!(
        sources(TrackFilter::album(AlbumId("none".into())))
            .await
            .is_empty()
    );
    // "Two" coming: nothing left to download from the phone.
    laptop.mark_downloading(&blob(2), true).await.unwrap();
    assert!(sources(in_album.clone()).await.is_empty());
    laptop.mark_downloading(&blob(2), false).await.unwrap();
    // A removed member is no source.
    laptop.remove_device(PHONE).await.unwrap();
    assert!(sources(in_album).await.is_empty());
}

#[tokio::test]
async fn file_holders_among_lists_each_blob_once_in_one_order() {
    let laptop = memory_catalog(LAPTOP).await;
    let phone = memory_catalog(PHONE).await;
    laptop.acquired_files(vec![blob(1)]).await.unwrap();
    phone.acquired_files(vec![blob(1), blob(2)]).await.unwrap();
    sync(&phone, &laptop).await;

    // More blobs than one chunk holds: the ones reported are all found.
    let mut asked: Vec<BlobId> = (0..=255u8).map(blob).collect();
    asked.extend((0..=255u8).map(|n| {
        let mut bytes = [n; 32];
        bytes[0] = n.wrapping_add(1);
        BlobId(bytes)
    }));
    let holders = laptop.file_holders_among(&asked).await.unwrap();
    let ids = |holders: &std::collections::HashMap<BlobId, Vec<tape_catalog::Device>>,
               blob: &BlobId|
     -> Vec<DeviceId> { holders[blob].iter().map(|device| device.id).collect() };
    assert_eq!(holders.len(), 2);
    assert_eq!(ids(&holders, &blob(1)), vec![LAPTOP, PHONE]);
    assert_eq!(ids(&holders, &blob(2)), vec![PHONE]);
    assert_eq!(
        holders[&blob(1)],
        laptop.file_holders(&blob(1)).await.unwrap()
    );
    assert!(laptop.file_holders_among(&[]).await.unwrap().is_empty());

    laptop.remove_device(PHONE).await.unwrap();
    let holders = laptop.file_holders_among(&asked).await.unwrap();
    assert_eq!(holders.len(), 1);
    assert_eq!(ids(&holders, &blob(1)), vec![LAPTOP]);
}

/// A catalog where only the files of "Alpha" and "Gamma" are on this device.
/// Alpha and Beta (Discovery) carry a tag; Gamma is by "Guest" on an album
/// of "Various".
async fn catalog_with_two_local_tracks() -> (Catalog, tape_core::TagId) {
    let catalog = memory_catalog(LAPTOP).await;
    let mut gamma = new_track("Gamma", "Compilation", 3);
    gamma.artist = "Guest".into();
    gamma.album_artist = Some("Various".into());
    let mut delta = new_track("Delta", "Far", 4);
    delta.artist = "Remote Only".into();
    let tracks = catalog
        .register_tracks(vec![
            new_track("Alpha", "Discovery", 1),
            new_track("Beta", "Discovery", 2),
            gamma,
            delta,
            new_track("Epsilon", "Homework", 5),
        ])
        .await
        .unwrap();
    let tag = catalog.create_tag("favourites").await.unwrap();
    catalog.add_tag_to_tracks(&tag, &tracks[..2]).await.unwrap();
    catalog
        .acquired_files(vec![blob(1), blob(3)])
        .await
        .unwrap();
    (catalog, tag)
}

async fn titles(catalog: &Catalog, filter: TrackFilter) -> Vec<String> {
    let mut titles: Vec<_> = catalog
        .tracks(TrackQuery::new().filter(filter))
        .await
        .unwrap()
        .into_iter()
        .map(|track| track.title)
        .collect();
    titles.sort();
    titles
}

#[tokio::test]
async fn the_local_filter_keeps_the_tracks_on_this_device() {
    let (catalog, tag) = catalog_with_two_local_tracks().await;
    assert_eq!(
        titles(&catalog, TrackFilter::local()).await,
        ["Alpha", "Gamma"]
    );
    assert_eq!(catalog.count_tracks(TrackFilter::local()).await.unwrap(), 2);

    // Combined with a tag: Beta has the tag but not its file.
    let tagged = TrackFilter::and(vec![TrackFilter::has_tag(tag), TrackFilter::local()]);
    assert_eq!(titles(&catalog, tagged.clone()).await, ["Alpha"]);
    assert_eq!(catalog.count_tracks(tagged).await.unwrap(), 1);

    // A file that leaves the device leaves the filter.
    catalog.released_file(&blob(1)).await.unwrap();
    assert_eq!(titles(&catalog, TrackFilter::local()).await, ["Gamma"]);
}

#[tokio::test]
async fn albums_under_the_local_filter_are_those_with_a_local_track() {
    let (catalog, tag) = catalog_with_two_local_tracks().await;
    let local = TrackFilter::local();
    let groups = catalog
        .album_groups(AlbumGroupQuery::new().tracks_matching(local.clone()))
        .await
        .unwrap();
    let mut albums: Vec<_> = groups
        .iter()
        .map(|group| (group.title.clone(), group.track_count))
        .collect();
    albums.sort();
    // Discovery counts only Alpha.
    assert_eq!(
        albums,
        [("Compilation".to_owned(), 1), ("Discovery".to_owned(), 1)]
    );
    assert_eq!(catalog.count_album_groups(&local).await.unwrap(), 2);

    let tagged = TrackFilter::and(vec![TrackFilter::has_tag(tag), local]);
    assert_eq!(catalog.count_album_groups(&tagged).await.unwrap(), 1);
    let groups = catalog
        .album_groups(AlbumGroupQuery::new().tracks_matching(tagged))
        .await
        .unwrap();
    assert_eq!(groups.len(), 1);
    assert_eq!(groups[0].title, "Discovery");
}

#[tokio::test]
async fn local_only_artists_are_those_named_on_a_local_track() {
    let (catalog, _) = catalog_with_two_local_tracks().await;
    let names = |artists: Vec<tape_core::Artist>| -> Vec<String> {
        artists.into_iter().map(|artist| artist.name).collect()
    };
    let all = catalog
        .artists(tape_core::ArtistQuery::new())
        .await
        .unwrap();
    assert_eq!(all.len(), 4);

    let query = tape_core::ArtistQuery {
        filter: TrackFilter::local(),
        ..tape_core::ArtistQuery::new()
    };
    // "Various" is only the album artist of a local track.
    assert_eq!(
        names(catalog.artists(query.clone()).await.unwrap()),
        ["Daft Punk", "Guest", "Various"]
    );

    // Pagination applies after the filter.
    let page = tape_core::ArtistQuery {
        limit: Some(1),
        offset: Some(2),
        ..query
    };
    assert_eq!(names(catalog.artists(page).await.unwrap()), ["Various"]);
}

/// A library with three albums and three artists; Discovery has a cover.
async fn catalog_with_albums_and_artists() -> Catalog {
    let catalog = memory_catalog(LAPTOP).await;
    let mut gamma = new_track("Gamma", "Compilation", 3);
    gamma.artist = "Guest".into();
    let mut delta = new_track("Delta", "Far", 4);
    delta.artist = "Remote Only".into();
    let tracks = catalog
        .register_tracks(vec![
            new_track("Alpha", "Discovery", 1),
            new_track("Beta", "Discovery", 2),
            gamma,
            delta,
        ])
        .await
        .unwrap();
    catalog
        .set_cover_arts(vec![(tracks[0].clone(), ops::BlobId([9; 32]), 700)])
        .await
        .unwrap();
    catalog
}

#[tokio::test]
async fn album_by_id_matches_the_full_read() {
    let catalog = catalog_with_albums_and_artists().await;
    let albums = catalog.albums(tape_core::AlbumQuery::new()).await.unwrap();
    assert_eq!(albums.len(), 3);
    for expected in &albums {
        assert_eq!(
            catalog.album(&expected.id).await.unwrap(),
            Some(expected.clone())
        );
    }
    assert_eq!(
        catalog
            .album(&tape_core::AlbumId("album:unknown".into()))
            .await
            .unwrap(),
        None
    );
}

#[tokio::test]
async fn artist_by_id_matches_the_full_read() {
    let catalog = catalog_with_albums_and_artists().await;
    let artists = catalog
        .artists(tape_core::ArtistQuery::new())
        .await
        .unwrap();
    assert_eq!(artists.len(), 3);
    for expected in &artists {
        assert_eq!(
            catalog.artist(&expected.id).await.unwrap(),
            Some(expected.clone())
        );
    }
    assert_eq!(
        catalog
            .artist(&ArtistId("artist:unknown".into()))
            .await
            .unwrap(),
        None
    );
}

// ---- Text search ---------------------------------------------------------

fn named(title: &str, artist: &str, album: &str, number: u8) -> NewTrack {
    NewTrack {
        artist: artist.into(),
        ..new_track(title, album, number)
    }
}

/// A library to search: a few artists with a few tracks each, and fillers.
async fn catalog_to_search() -> Catalog {
    let catalog = memory_catalog(LAPTOP).await;
    let mut tracks = vec![
        named("Angel Echoes", "Four Tet", "There Is Love in You", 1),
        named("Love Cry", "Four Tet", "There Is Love in You", 2),
        named("Sing", "Four Tet", "There Is Love in You", 3),
        named("Skttrbrain (Four Tet RMX)", "Skream", "Singles", 4),
        named("Tether", "Caribou", "Swim", 5),
        named("Hidden Place", "Björk", "Vespertine", 6),
        named("Pagan Poetry", "Björk", "Vespertine", 7),
        named("Jóga", "Björk", "Homogenic", 8),
        named("Airbag", "Radiohead", "OK Computer", 9),
        named("Paranoid Android", "Radiohead", "OK Computer", 10),
        named("Karma Police", "Radiohead", "OK Computer", 11),
        named("Hells Bells", "AC/DC", "Back in Black", 12),
        named("Back in Black", "AC/DC", "Back in Black", 13),
        named("Rock and Roll Train", "AC/DC", "Black Ice", 14),
    ];
    // Others, so that a word is rare or common as in a real library.
    let fillers = [
        ("So What", "Miles Davis", "Kind of Blue"),
        ("Blue in Green", "Miles Davis", "Kind of Blue"),
        ("Freddie Freeloader", "Miles Davis", "Kind of Blue"),
        ("Giant Steps", "John Coltrane", "Giant Steps"),
        ("Naima", "John Coltrane", "Giant Steps"),
        ("Around the World", "Daft Punk", "Homework"),
        ("Da Funk", "Daft Punk", "Homework"),
        ("Harder Better Faster Stronger", "Daft Punk", "Discovery"),
        (
            "Roygbiv",
            "Boards of Canada",
            "Music Has the Right to Children",
        ),
        (
            "Aquarius",
            "Boards of Canada",
            "Music Has the Right to Children",
        ),
        ("Windowlicker", "Aphex Twin", "Windowlicker"),
        ("Xtal", "Aphex Twin", "Selected Ambient Works"),
        ("Teardrop", "Massive Attack", "Mezzanine"),
        ("Angel", "Massive Attack", "Mezzanine"),
        ("Glory Box", "Portishead", "Dummy"),
        ("Roads", "Portishead", "Dummy"),
        ("Windswept", "Nils Frahm", "Spaces"),
        ("Says", "Nils Frahm", "Spaces"),
        ("Intro", "The xx", "xx"),
        ("Islands", "The xx", "xx"),
    ];
    for (title, artist, album) in fillers {
        let number = 20 + tracks.len() as u8;
        tracks.push(named(title, artist, album, number));
    }
    catalog.register_tracks(tracks).await.unwrap();
    catalog
}

/// The titles of all the tracks a search finds, sorted.
async fn found_titles(catalog: &Catalog, text: &str) -> Vec<String> {
    let found = catalog.search(text, 1000).await.unwrap();
    let mut titles: Vec<_> = found
        .into_iter()
        .filter_map(|hit| match hit {
            tape_catalog::SearchResult::Track(track) => Some(track.title),
            _ => None,
        })
        .collect();
    titles.sort();
    titles
}

#[tokio::test]
async fn a_search_finds_the_tracks_whose_names_share_its_trigrams() {
    let catalog = catalog_to_search().await;

    // A word's start finds the words (and names) that begin with it.
    let found = found_titles(&catalog, "tet").await;
    for expected in [
        "Tether",
        "Angel Echoes",
        "Love Cry",
        "Sing",
        "Skttrbrain (Four Tet RMX)",
    ] {
        assert!(
            found.iter().any(|title| title == expected),
            "tet: {found:?}"
        );
    }

    // Accents are folded, both ways.
    let found = found_titles(&catalog, "bjork").await;
    for expected in ["Hidden Place", "Pagan Poetry", "Jóga"] {
        assert!(
            found.iter().any(|title| title == expected),
            "bjork: {found:?}"
        );
    }
    assert!(
        found_titles(&catalog, "joga")
            .await
            .contains(&"Jóga".to_owned())
    );

    // A typo still shares most of the trigrams.
    let found = found_titles(&catalog, "radohead").await;
    for expected in ["Airbag", "Paranoid Android", "Karma Police"] {
        assert!(
            found.iter().any(|title| title == expected),
            "radohead: {found:?}"
        );
    }

    // Punctuation separates words and is not typed.
    for query in ["acdc", "ac/dc", "AC DC"] {
        let found = found_titles(&catalog, query).await;
        for expected in ["Hells Bells", "Back in Black", "Rock and Roll Train"] {
            assert!(
                found.iter().any(|title| title == expected),
                "{query}: {found:?}"
            );
        }
    }
}

fn artist_names(results: &[tape_catalog::SearchResult]) -> Vec<&str> {
    results
        .iter()
        .filter_map(|hit| match hit {
            tape_catalog::SearchResult::Artist(a) => Some(a.name.as_str()),
            _ => None,
        })
        .collect()
}

fn album_titles(results: &[tape_catalog::SearchResult]) -> Vec<&str> {
    results
        .iter()
        .filter_map(|hit| match hit {
            tape_catalog::SearchResult::Album(a) => Some(a.title.as_str()),
            _ => None,
        })
        .collect()
}

fn track_titles(results: &[tape_catalog::SearchResult]) -> Vec<&str> {
    results
        .iter()
        .filter_map(|hit| match hit {
            tape_catalog::SearchResult::Track(t) => Some(t.title.as_str()),
            _ => None,
        })
        .collect()
}

fn found_tracks(results: &[tape_catalog::SearchResult]) -> Vec<&tape_catalog::FoundTrack> {
    results
        .iter()
        .filter_map(|hit| match hit {
            tape_catalog::SearchResult::Track(t) => Some(t),
            _ => None,
        })
        .collect()
}

fn found_albums(results: &[tape_catalog::SearchResult]) -> Vec<&tape_catalog::FoundAlbum> {
    results
        .iter()
        .filter_map(|hit| match hit {
            tape_catalog::SearchResult::Album(a) => Some(a),
            _ => None,
        })
        .collect()
}

#[tokio::test]
async fn a_search_finds_artists_albums_and_tracks_with_accents_folded() {
    let catalog = catalog_to_search().await;
    let found = catalog.search("bjork", 50).await.unwrap();
    // Exact primary match on the artist comes first in the merged list.
    assert!(matches!(
        found.first(),
        Some(tape_catalog::SearchResult::Artist(a)) if a.name == "Björk"
    ));
    assert_eq!(artist_names(&found), ["Björk"]);
    let mut albums = album_titles(&found);
    albums.sort_unstable();
    assert_eq!(albums, ["Homogenic", "Vespertine"]);
    assert!(found_albums(&found).iter().all(|a| a.artist == "Björk"));
    let mut tracks = track_titles(&found);
    tracks.sort_unstable();
    assert_eq!(tracks, ["Hidden Place", "Jóga", "Pagan Poetry"]);
}

#[tokio::test]
async fn a_search_takes_half_typed_words_and_typos() {
    let catalog = catalog_to_search().await;
    let found = catalog.search("radioh", 50).await.unwrap();
    assert_eq!(artist_names(&found), ["Radiohead"]);
    assert_eq!(album_titles(&found), ["OK Computer"]);
    assert_eq!(found_tracks(&found).len(), 3);

    let found = catalog.search("radohead", 50).await.unwrap();
    assert_eq!(artist_names(&found), ["Radiohead"]);
    assert_eq!(album_titles(&found), ["OK Computer"]);
}

#[tokio::test]
async fn an_album_artist_finds_the_artist_album_and_track() {
    let catalog = memory_catalog(LAPTOP).await;
    catalog
        .register_tracks(vec![NewTrack {
            artist: "Guest Singer".into(),
            album_artist: Some("Orchestra Baobab".into()),
            artist_sort_name: None,
            album_artist_sort_name: None,
            ..new_track("Duet", "Night Sessions", 1)
        }])
        .await
        .unwrap();
    let found = catalog.search("baobab", 50).await.unwrap();
    assert_eq!(artist_names(&found), ["Orchestra Baobab"]);
    assert_eq!(album_titles(&found), ["Night Sessions"]);
    assert_eq!(found_albums(&found)[0].artist, "Orchestra Baobab");
    assert_eq!(track_titles(&found), ["Duet"]);
}

#[tokio::test]
async fn a_track_without_an_album_adds_no_album() {
    let catalog = memory_catalog(LAPTOP).await;
    catalog
        .register_tracks(vec![NewTrack {
            artist: "Lonely Artist".into(),
            album: None,
            ..new_track("Standalone Song", "unused", 1)
        }])
        .await
        .unwrap();
    let found = catalog.search("standalone", 50).await.unwrap();
    assert_eq!(track_titles(&found), ["Standalone Song"]);
    assert!(album_titles(&found).is_empty());
    let found = catalog.search("lonely", 50).await.unwrap();
    assert_eq!(artist_names(&found), ["Lonely Artist"]);
    assert!(album_titles(&found).is_empty());
}

#[tokio::test]
async fn a_search_ranks_the_exact_name_first_and_respects_the_limit() {
    let catalog = memory_catalog(LAPTOP).await;
    let mut tracks = vec![
        named("Song", "Tetris", "Games", 1),
        named("Song", "Tet", "Short", 2),
    ];
    for n in 0..5u8 {
        tracks.push(named(&format!("Piece {n}"), "Tet", "Short", 10 + n));
    }
    catalog.register_tracks(tracks).await.unwrap();
    let found = catalog.search("tet", 50).await.unwrap();
    assert!(matches!(
        found.first(),
        Some(tape_catalog::SearchResult::Artist(a)) if a.name == "Tet"
    ));
    assert_eq!(artist_names(&found).first(), Some(&"Tet"));
    assert_eq!(album_titles(&found).first(), Some(&"Short"));

    let found = catalog.search("tet", 3).await.unwrap();
    assert_eq!(found.len(), 3);
    assert_eq!(artist_names(&found).first(), Some(&"Tet"));
    assert!(catalog.search("tet", 0).await.unwrap().is_empty());
}

#[tokio::test]
async fn a_search_of_a_blank_text_finds_nothing() {
    let catalog = catalog_to_search().await;
    for text in ["", "   ", "!?"] {
        let found = catalog.search(text, 50).await.unwrap();
        assert!(found.is_empty());
    }
}

#[tokio::test]
async fn an_edited_track_is_found_by_its_new_names_and_not_its_old_ones() {
    let catalog = catalog_to_search().await;
    let track = found_tracks(&catalog.search("airbag", 50).await.unwrap())[0].clone();
    assert_eq!(track.title, "Airbag");
    let id = ops::TrackId::try_from(&track.id).unwrap();

    catalog
        .set_track_field(&track.id, TrackValue::Title("Exit Music".into()))
        .await
        .unwrap();
    let results = catalog.search("exit", 50).await.unwrap();
    let by_new = found_tracks(&results);
    assert_eq!(by_new.len(), 1);
    assert_eq!(by_new[0].id, track.id);
    let by_old = found_titles(&catalog, "airbag").await;
    assert!(
        !by_old.iter().any(|title| title == "Exit Music"),
        "airbag found: {by_old:?}"
    );

    // Names the track is listed under, and the ids that derive from them.
    catalog
        .write(vec![
            OperationKind::SetTrackField {
                track: id,
                value: TrackValue::AlbumArtist("Various Artists".into()),
            },
            OperationKind::SetTrackField {
                track: id,
                value: TrackValue::Album("Compilation of Aliens".into()),
            },
        ])
        .await
        .unwrap();
    let edited = catalog.track(&track.id).await.unwrap().unwrap();
    assert_eq!(edited.artist_id.0, "artist:Radiohead");
    assert_eq!(edited.album_id.0, "Various Artists\0Compilation of Aliens");
    for query in ["various", "compilation"] {
        let found = catalog.search(query, 50).await.unwrap();
        let ids: Vec<_> = found_tracks(&found).into_iter().map(|t| &t.id).collect();
        assert!(ids.contains(&&track.id), "{query}: {found:?}");
    }
    // The album is the new one, alone, and the old one lost a track.
    let groups = catalog.album_groups(AlbumGroupQuery::new()).await.unwrap();
    let new_album = groups
        .iter()
        .find(|group| group.title == "Compilation of Aliens")
        .unwrap();
    assert_eq!(new_album.track_count, 1);
    assert_eq!(new_album.artist_name.as_deref(), Some("Various Artists"));
    let old_album = groups
        .iter()
        .find(|group| group.title == "OK Computer")
        .unwrap();
    assert_eq!(old_album.track_count, 2);

    // Clearing the album artist and the album takes the track back, and prunes
    // the now-empty album and album artist from search.
    catalog
        .clear_track_field(&track.id, TrackField::AlbumArtist)
        .await
        .unwrap();
    catalog
        .clear_track_field(&track.id, TrackField::Album)
        .await
        .unwrap();
    let cleared = catalog.track(&track.id).await.unwrap().unwrap();
    assert_eq!(cleared.album, None);
    assert_eq!(cleared.album_artist, None);
    let by_credit = catalog.search("various", 50).await.unwrap();
    assert!(
        found_tracks(&by_credit)
            .iter()
            .all(|found| found.id != track.id)
    );
    assert!(!artist_names(&by_credit).contains(&"Various Artists"));
    let by_album = catalog.search("compilation", 50).await.unwrap();
    assert!(!album_titles(&by_album).contains(&"Compilation of Aliens"));
}

#[tokio::test]
async fn a_deleted_track_is_not_found() {
    let catalog = catalog_to_search().await;
    let track = found_tracks(&catalog.search("paranoid", 50).await.unwrap())[0].clone();
    assert_eq!(track.title, "Paranoid Android");
    catalog.delete_track(&track.id).await.unwrap();
    let found = found_titles(&catalog, "paranoid").await;
    assert!(
        !found.iter().any(|title| title == "Paranoid Android"),
        "{found:?}"
    );
    let found = found_titles(&catalog, "radiohead").await;
    assert!(found.iter().any(|title| title == "Karma Police"));
}

/// A failing write leaves the search as it was, and a rebuild must give the
/// same search.
#[tokio::test]
async fn the_search_survives_failures_and_rebuilds() {
    let catalog = catalog_to_search().await;
    let before = found_titles(&catalog, "tet").await;

    // Many tracks, the last one invalid.
    let mut many: Vec<_> = (0..120u8)
        .map(|n| named(&format!("Quux {n}"), "Quux Artist", "Quux Album", n))
        .collect();
    many.push(named("", "Quux Artist", "Quux Album", 200));
    assert!(catalog.register_tracks(many.clone()).await.is_err());
    assert_eq!(found_titles(&catalog, "tet").await, before);
    assert!(found_titles(&catalog, "quux").await.is_empty());

    many.pop();
    catalog.register_tracks(many).await.unwrap();
    // The scores depend on the whole library, so what a text finds can
    // change with 120 more tracks; the tracks it is about stay found.
    let after = found_titles(&catalog, "tet").await;
    for expected in ["Tether", "Sing", "Love Cry"] {
        assert!(after.iter().any(|title| title == expected), "{after:?}");
    }
    assert_eq!(found_titles(&catalog, "quux").await.len(), 120);

    // A rebuild gives the same index as the writes did.
    catalog.rebuild().await.unwrap();
    assert_eq!(found_titles(&catalog, "tet").await, after);
    assert_eq!(found_titles(&catalog, "quux").await.len(), 120);
    // And it is live again: a write is searchable.
    catalog
        .register_tracks(vec![named("Zebra Crossing", "Zed", "Z", 1)])
        .await
        .unwrap();
    assert_eq!(found_titles(&catalog, "zebra").await, ["Zebra Crossing"]);
}

/// Reads go through their own connections: while a write has its transaction
/// open they neither wait for it nor fail, and see the library as it was
/// before the write or after it, never in between.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn reads_during_a_write_see_the_library_before_or_after_it() {
    let dir = tempfile::tempdir().unwrap();
    for path in [":memory:".into(), dir.path().join("library.db")] {
        let catalog = Catalog::create(common::config(LAPTOP, path)).await.unwrap();
        catalog
            .register_tracks(vec![named("Before", "Artist", "Album", 1)])
            .await
            .unwrap();
        let writer = {
            let catalog = catalog.clone();
            tokio::spawn(async move {
                let tracks = (0..200u8)
                    .map(|n| named(&format!("During {n}"), "Artist", "Album", n))
                    .collect();
                catalog.register_tracks(tracks).await.unwrap();
            })
        };
        let readers: Vec<_> = (0..3)
            .map(|_| {
                let catalog = catalog.clone();
                tokio::spawn(async move {
                    let mut seen = Vec::new();
                    for _ in 0..60 {
                        seen.push(catalog.count_tracks(TrackFilter::All).await.unwrap());
                        catalog
                            .track_view_rows(TrackQuery::new().limit(20))
                            .await
                            .unwrap();
                        catalog.album_groups(AlbumGroupQuery::new()).await.unwrap();
                        tokio::task::yield_now().await;
                    }
                    seen
                })
            })
            .collect();
        for reader in readers {
            for count in reader.await.unwrap() {
                assert!(count == 1 || count == 201, "{count} tracks seen");
            }
        }
        writer.await.unwrap();
        assert_eq!(catalog.count_tracks(TrackFilter::All).await.unwrap(), 201);
    }
}

/// Pages of a sorted list, which the query reads from an index and stops
/// after, are the pages of the whole sort.
#[tokio::test]
async fn pages_of_a_sorted_list_are_the_pages_of_the_whole_list() {
    let catalog = memory_catalog(LAPTOP).await;
    let mut tracks = Vec::new();
    for artist in 0..6u8 {
        for album in 0..3u8 {
            for number in 1..=4u8 {
                let mut track = named(
                    &format!("Song {number}{}", if number % 2 == 0 { "b" } else { "A" }),
                    &format!("Artist {}", artist % 4),
                    &format!("Album {}", album + artist % 2),
                    artist * 12 + album * 4 + number,
                );
                track.year = Some(2000 + u32::from((album + artist) % 3) * 5);
                track.track_number = Some(u32::from(number));
                tracks.push(track);
            }
        }
    }
    catalog.register_tracks(tracks).await.unwrap();

    let sorts = [
        vec![
            TrackSort::Artist,
            TrackSort::Year,
            TrackSort::Album,
            TrackSort::TrackNumber,
        ],
        vec![TrackSort::Title, TrackSort::Year],
        vec![TrackSort::Year, TrackSort::Title],
    ];
    for sort in sorts {
        for ascending in [true, false] {
            let query = TrackQuery::new()
                .sort(sort.clone())
                .sort_ascending(ascending);
            let whole: Vec<_> = catalog
                .track_view_rows(query.clone())
                .await
                .unwrap()
                .into_iter()
                .map(|row| row.track_id)
                .collect();
            assert_eq!(whole.len(), 72);
            for (limit, offset) in [
                (1, 0),
                (7, 0),
                (7, 14),
                (10, 65),
                (200, 0),
                (5, 71),
                (5, 200),
            ] {
                let page: Vec<_> = catalog
                    .track_view_rows(query.clone().limit(limit).offset(offset))
                    .await
                    .unwrap()
                    .into_iter()
                    .map(|row| row.track_id)
                    .collect();
                let expected: Vec<_> = whole
                    .iter()
                    .skip(offset as usize)
                    .take(limit as usize)
                    .cloned()
                    .collect();
                assert_eq!(
                    page, expected,
                    "{sort:?} ascending={ascending} {limit}@{offset}"
                );
            }
            // Under a filter too.
            let filtered = query
                .clone()
                .filter(TrackFilter::artist(ArtistId("artist:Artist 0".into())));
            let whole: Vec<_> = catalog.tracks(filtered.clone()).await.unwrap();
            let page = catalog.tracks(filtered.limit(5).offset(3)).await.unwrap();
            assert_eq!(
                page.iter().map(|t| &t.id).collect::<Vec<_>>(),
                whole
                    .iter()
                    .skip(3)
                    .take(5)
                    .map(|t| &t.id)
                    .collect::<Vec<_>>(),
                "{sort:?} ascending={ascending} filtered"
            );
        }
    }
}

#[tokio::test]
async fn artist_filters_match_all_tags_and_local_status_on_the_same_track() {
    use tape_core::ArtistQuery;
    let catalog = memory_catalog(LAPTOP).await;
    let mut first = new_track("Both tags, remote", "One", 41);
    first.artist = "Alpha".into();
    first.album_artist = Some("Credit".into());
    let mut second = new_track("One tag, local", "Two", 42);
    second.artist = "Alpha".into();
    let mut third = new_track("Other artist", "Three", 43);
    third.artist = "Beta".into();
    let tracks = catalog
        .register_tracks(vec![first, second, third])
        .await
        .unwrap();
    catalog
        .released_files(vec![blob(41), blob(42), blob(43)])
        .await
        .unwrap();
    catalog
        .acquired_files(vec![blob(42), blob(43)])
        .await
        .unwrap();
    let a = catalog.create_tag("a").await.unwrap();
    let b = catalog.create_tag("b").await.unwrap();
    catalog.add_tag_to_tracks(&a, &tracks[..2]).await.unwrap();
    catalog
        .add_tag_to_tracks(&b, &[tracks[0].clone(), tracks[2].clone()])
        .await
        .unwrap();
    let filter = TrackFilter::has_all_tags(vec![a, b]);
    let names = |rows: Vec<tape_core::Artist>| {
        rows.into_iter()
            .map(|artist| artist.name)
            .collect::<Vec<_>>()
    };
    let tagged = ArtistQuery {
        filter: filter.clone(),
        ..ArtistQuery::new()
    };
    assert_eq!(
        names(catalog.artists(tagged).await.unwrap()),
        ["Alpha", "Credit"]
    );
    let local = ArtistQuery {
        filter: TrackFilter::and(vec![filter, TrackFilter::local()]),
        ..ArtistQuery::new()
    };
    assert!(
        catalog.artists(local.clone()).await.unwrap().is_empty(),
        "another local track by Alpha must not satisfy the tags on its remote track"
    );
    catalog.acquired_files(vec![blob(41)]).await.unwrap();
    assert_eq!(
        names(catalog.artists(local.clone()).await.unwrap()),
        ["Alpha", "Credit"]
    );
    let page = ArtistQuery {
        limit: Some(1),
        offset: Some(1),
        ..local
    };
    assert_eq!(names(catalog.artists(page).await.unwrap()), ["Credit"]);
    let untagged = ArtistQuery {
        filter: TrackFilter::has_no_tags(),
        ..ArtistQuery::new()
    };
    assert!(catalog.artists(untagged).await.unwrap().is_empty());
}

#[tokio::test]
async fn metadata_patch_is_atomic_replicated_and_regroups_albums() {
    use tape_catalog::TrackEdit;
    let catalog = memory_catalog(LAPTOP).await;
    let peer = empty_catalog(PHONE).await;
    let ids = catalog
        .register_tracks(vec![new_track("A", "Old", 1), new_track("B", "Old", 2)])
        .await
        .unwrap();
    let edits = ids
        .iter()
        .map(|id| TrackEdit {
            track: id.clone(),
            field: TrackField::Album,
            before: Some(TrackValue::Album("Old".into())),
            after: Some(TrackValue::Album("New".into())),
        })
        .collect();
    let result = catalog.edit_tracks(edits).await.unwrap();
    assert_eq!(result.written, 2);
    assert!(result.conflicts.is_empty());
    let first = catalog.track(&ids[0]).await.unwrap().unwrap();
    let second = catalog.track(&ids[1]).await.unwrap().unwrap();
    assert_eq!(first.album_id, second.album_id);
    assert!(
        catalog
            .album_groups(AlbumGroupQuery::new())
            .await
            .unwrap()
            .iter()
            .all(|a| a.title == "New")
    );
    sync(&catalog, &peer).await;
    assert_eq!(
        catalog.tracks(TrackQuery::new()).await.unwrap(),
        peer.tracks(TrackQuery::new()).await.unwrap()
    );
    catalog.rebuild().await.unwrap();
    assert_eq!(
        catalog.tracks(TrackQuery::new()).await.unwrap(),
        peer.tracks(TrackQuery::new()).await.unwrap()
    );
}

#[tokio::test]
async fn metadata_patch_conflict_keeps_every_field_and_deleted_track_is_a_conflict() {
    use tape_catalog::TrackEdit;
    let catalog = memory_catalog(LAPTOP).await;
    let ids = catalog
        .register_tracks(vec![new_track("A", "Old", 1), new_track("B", "Old", 2)])
        .await
        .unwrap();
    let edit = |id: tape_core::TrackId| TrackEdit {
        track: id,
        field: TrackField::Album,
        before: Some(TrackValue::Album("Old".into())),
        after: Some(TrackValue::Album("Draft".into())),
    };
    catalog
        .set_track_field(&ids[0], TrackValue::Album("Peer edit".into()))
        .await
        .unwrap();
    let count = catalog.operations().await.unwrap().len();
    let result = catalog
        .edit_tracks(vec![edit(ids[0].clone()), edit(ids[1].clone())])
        .await
        .unwrap();
    assert_eq!(result.conflicts, vec![(ids[0].clone(), TrackField::Album)]);
    assert_eq!(result.written, 0);
    assert_eq!(catalog.operations().await.unwrap().len(), count);
    assert_eq!(
        catalog
            .track(&ids[1])
            .await
            .unwrap()
            .unwrap()
            .album
            .as_deref(),
        Some("Old")
    );
    catalog.delete_track(&ids[1]).await.unwrap();
    assert_eq!(
        catalog
            .edit_tracks(vec![edit(ids[1].clone())])
            .await
            .unwrap()
            .conflicts
            .len(),
        1
    );
}

#[tokio::test]
async fn metadata_patch_rolls_back_invalid_values_and_does_not_write_noops() {
    use tape_catalog::TrackEdit;
    let catalog = memory_catalog(LAPTOP).await;
    let id = catalog
        .register_tracks(vec![new_track("A", "Old", 1)])
        .await
        .unwrap()
        .remove(0);
    let before = catalog.operations().await.unwrap().len();
    let album = TrackEdit {
        track: id.clone(),
        field: TrackField::Album,
        before: Some(TrackValue::Album("Old".into())),
        after: Some(TrackValue::Album("New".into())),
    };
    let title = TrackEdit {
        track: id.clone(),
        field: TrackField::Title,
        before: Some(TrackValue::Title("A".into())),
        after: Some(TrackValue::Title("x".repeat(ops::MAX_TEXT_BYTES + 1))),
    };
    assert!(
        catalog
            .edit_tracks(vec![album.clone(), title])
            .await
            .is_err()
    );
    assert_eq!(catalog.operations().await.unwrap().len(), before);
    assert_eq!(
        catalog.track(&id).await.unwrap().unwrap().album.as_deref(),
        Some("Old")
    );
    let mut noop = album.clone();
    noop.after = noop.before.clone();
    assert_eq!(catalog.edit_tracks(vec![noop]).await.unwrap().written, 0);
    assert_eq!(catalog.operations().await.unwrap().len(), before);
    assert!(
        catalog
            .edit_tracks(vec![album.clone(), album])
            .await
            .is_err()
    );
}
async fn tag_order(catalog: &Catalog, tag: &tape_core::TagId) -> Vec<tape_core::TrackId> {
    catalog
        .tracks(
            TrackQuery::new()
                .filter(TrackFilter::has_tag(tag.clone()))
                .sort([TrackSort::TagOrder]),
        )
        .await
        .unwrap()
        .into_iter()
        .map(|t| t.id)
        .collect()
}

#[tokio::test]
async fn tag_order_appends_moves_retags_and_pages() {
    let catalog = memory_catalog(LAPTOP).await;
    let t = catalog
        .register_tracks(
            (0..6)
                .map(|i| new_track(&format!("Song {i}"), "Album", i))
                .collect(),
        )
        .await
        .unwrap();
    let tag = catalog.create_tag("playlist").await.unwrap();
    catalog.add_tag_to_tracks(&tag, &t[..3]).await.unwrap();
    catalog.add_tag_to_tracks(&tag, &t[1..]).await.unwrap();
    assert_eq!(tag_order(&catalog, &tag).await, t);
    // Nested, as playback narrows a listing's filter.
    let same_tag = TrackFilter::and(vec![
        TrackFilter::and(vec![
            TrackFilter::has_tag(tag.clone()),
            TrackFilter::or(vec![TrackFilter::Ids(t.clone()), TrackFilter::Local]),
        ]),
        TrackFilter::Ids(t.clone()),
    ]);
    let ids: Vec<_> = catalog
        .tracks(
            TrackQuery::new()
                .filter(same_tag)
                .sort([TrackSort::TagOrder]),
        )
        .await
        .unwrap()
        .into_iter()
        .map(|track| track.id)
        .collect();
    assert_eq!(ids, t);
    catalog
        .move_tracks_in_tag(&tag, &t[4..], &Placement::Before(t[0].clone()))
        .await
        .unwrap();
    assert_eq!(
        tag_order(&catalog, &tag).await,
        vec![
            t[4].clone(),
            t[5].clone(),
            t[0].clone(),
            t[1].clone(),
            t[2].clone(),
            t[3].clone()
        ]
    );
    catalog
        .move_tracks_in_tag(&tag, &t[4..], &Placement::After(t[3].clone()))
        .await
        .unwrap();
    assert_eq!(tag_order(&catalog, &tag).await, t);
    // Given in another order, they keep theirs.
    catalog
        .move_tracks_in_tag(
            &tag,
            &[t[5].clone(), t[4].clone()],
            &Placement::Before(t[2].clone()),
        )
        .await
        .unwrap();
    let expected = vec![
        t[0].clone(),
        t[1].clone(),
        t[4].clone(),
        t[5].clone(),
        t[2].clone(),
        t[3].clone(),
    ];
    assert_eq!(tag_order(&catalog, &tag).await, expected);
    for ascending in [true, false] {
        let mut expected = expected.clone();
        if !ascending {
            expected.reverse();
        }
        let page = catalog
            .tracks(
                TrackQuery::new()
                    .filter(TrackFilter::and(vec![
                        TrackFilter::All,
                        TrackFilter::has_tag(tag.clone()),
                    ]))
                    .sort([TrackSort::TagOrder])
                    .sort_ascending(ascending)
                    .offset(1)
                    .limit(3),
            )
            .await
            .unwrap();
        assert_eq!(
            page.into_iter().map(|t| t.id).collect::<Vec<_>>(),
            expected[1..4]
        );
    }
    let clock = catalog.clock().await.unwrap();
    catalog.add_tag_to_tracks(&tag, &t).await.unwrap();
    assert_eq!(catalog.clock().await.unwrap(), clock);
    catalog
        .remove_tag_from_tracks(&tag, std::slice::from_ref(&t[1]))
        .await
        .unwrap();
    assert_eq!(snapshot(&catalog).await.positions.len(), 6);
    catalog.add_tag_to_tracks(&tag, &t[1..2]).await.unwrap();
    assert_eq!(tag_order(&catalog, &tag).await.last(), Some(&t[1]));
    for (moved, placement) in [
        (
            vec![t[0].clone(), t[0].clone()],
            Placement::After(t[1].clone()),
        ),
        (vec![t[0].clone()], Placement::Before(t[0].clone())),
        (vec![t[0].clone()], Placement::After(t[0].clone())),
    ] {
        assert!(matches!(
            catalog.move_tracks_in_tag(&tag, &moved, &placement).await,
            Err(CatalogError::InvalidInput(_))
        ));
    }
    catalog
        .remove_tag_from_tracks(&tag, std::slice::from_ref(&t[0]))
        .await
        .unwrap();
    assert!(matches!(
        catalog
            .move_tracks_in_tag(&tag, &t[..1], &Placement::After(t[1].clone()))
            .await,
        Err(CatalogError::InvalidInput(_))
    ));
    for placement in [
        Placement::Before(t[0].clone()),
        Placement::After(t[0].clone()),
    ] {
        assert!(matches!(
            catalog.move_tracks_in_tag(&tag, &t[1..2], &placement).await,
            Err(CatalogError::InvalidInput(_))
        ));
    }
    catalog.delete_track(&t[0]).await.unwrap();
    assert_eq!(snapshot(&catalog).await.positions.len(), 5);
    catalog.delete_tag(&tag).await.unwrap();
    assert!(snapshot(&catalog).await.positions.is_empty());
    for filter in [
        TrackFilter::All,
        TrackFilter::has_any_tag(vec![tag.clone()]),
        TrackFilter::or(vec![TrackFilter::has_tag(tag.clone())]),
        TrackFilter::and(vec![
            TrackFilter::has_tag(tag.clone()),
            TrackFilter::has_tag("other"),
        ]),
    ] {
        assert!(matches!(
            catalog
                .tracks(TrackQuery::new().filter(filter).sort([TrackSort::TagOrder]))
                .await,
            Err(CatalogError::InvalidInput(_))
        ));
    }
}

#[tokio::test]
async fn tag_order_appends_after_tracks_still_tagged() {
    let catalog = memory_catalog(LAPTOP).await;
    let t = catalog
        .register_tracks(vec![new_track("A", "Album", 1), new_track("B", "Album", 2)])
        .await
        .unwrap();
    let tag = catalog.create_tag("playlist").await.unwrap();
    catalog.add_tag_to_tracks(&tag, &t[..1]).await.unwrap();
    catalog
        .remove_tag_from_tracks(&tag, std::slice::from_ref(&t[0]))
        .await
        .unwrap();
    // The tag is empty again: the untagged track's row does not count.
    catalog.add_tag_to_tracks(&tag, &t[1..]).await.unwrap();
    let key = (
        ops::TagId::try_from(&tag).unwrap(),
        ops::TrackId::try_from(&t[1]).unwrap(),
    );
    assert_eq!(
        snapshot(&catalog).await.positions[&key].0,
        ops::Position::first()
    );
}

#[tokio::test]
async fn tag_order_splits_concurrent_ties() {
    let a = memory_catalog(LAPTOP).await;
    let b = memory_catalog(PHONE).await;
    let t = a
        .register_tracks((0..6).map(|i| new_track("Song", "Album", i)).collect())
        .await
        .unwrap();
    let tag = a.create_tag("playlist").await.unwrap();
    a.add_tag_to_tracks(&tag, &t).await.unwrap();
    sync(&a, &b).await;
    let middle = ops::Position::first().after().unwrap();
    let kind = |i| OperationKind::MoveTrackInTag {
        track: ops::TrackId::try_from(&t[i]).unwrap(),
        tag: ops::TagId::try_from(&tag).unwrap(),
        position: middle.clone(),
    };
    let wall = Timestamp(
        a.operations()
            .await
            .unwrap()
            .iter()
            .map(|o| o.timestamp.0)
            .max()
            .unwrap()
            + 100,
    );
    a.write_at(wall, vec![kind(1), kind(2)]).await.unwrap();
    b.write_at(wall, vec![kind(3)]).await.unwrap();
    sync(&a, &b).await;
    sync(&b, &a).await;
    a.move_tracks_in_tag(&tag, &t[5..], &Placement::Before(t[2].clone()))
        .await
        .unwrap();
    let expected = vec![
        t[0].clone(),
        t[1].clone(),
        t[5].clone(),
        t[2].clone(),
        t[3].clone(),
        t[4].clone(),
    ];
    assert_eq!(tag_order(&a, &tag).await, expected);
    sync(&a, &b).await;
    assert_eq!(snapshot(&a).await, snapshot(&b).await);
    let state = snapshot(&a).await;
    let positions: Vec<_> = expected
        .iter()
        .map(|id| {
            &state.positions[&(
                ops::TagId::try_from(&tag).unwrap(),
                ops::TrackId::try_from(id).unwrap(),
            )]
                .0
        })
        .collect();
    assert!(positions.windows(2).all(|p| p[0] < p[1]));
}

#[tokio::test]
async fn tag_order_moves_after_a_track() {
    let a = memory_catalog(LAPTOP).await;
    let b = memory_catalog(PHONE).await;
    let t = a
        .register_tracks((0..6).map(|i| new_track("Song", "Album", i)).collect())
        .await
        .unwrap();
    let tag = a.create_tag("playlist").await.unwrap();
    a.add_tag_to_tracks(&tag, &t).await.unwrap();
    let ids = |order: [usize; 6]| order.map(|i| t[i].clone()).to_vec();

    a.move_tracks_in_tag(&tag, &t[..2], &Placement::After(t[5].clone()))
        .await
        .unwrap();
    assert_eq!(tag_order(&a, &tag).await, ids([2, 3, 4, 5, 0, 1]));
    a.move_tracks_in_tag(&tag, &t[4..5], &Placement::After(t[2].clone()))
        .await
        .unwrap();
    assert_eq!(tag_order(&a, &tag).await, ids([2, 4, 3, 5, 0, 1]));

    // Tracks 1, 2 and 3 end up at equal positions, as after two offline appends.
    sync(&a, &b).await;
    let middle = ops::Position::first().after().unwrap();
    let kind = |i| OperationKind::MoveTrackInTag {
        track: ops::TrackId::try_from(&t[i]).unwrap(),
        tag: ops::TagId::try_from(&tag).unwrap(),
        position: middle.clone(),
    };
    let wall = Timestamp(
        a.operations()
            .await
            .unwrap()
            .iter()
            .map(|o| o.timestamp.0)
            .max()
            .unwrap()
            + 100,
    );
    a.write_at(wall, vec![kind(1), kind(2)]).await.unwrap();
    b.write_at(wall, vec![kind(3)]).await.unwrap();
    sync(&a, &b).await;
    sync(&b, &a).await;
    let tied = tag_order(&a, &tag).await;
    assert_eq!(tag_order(&b, &tag).await, tied);
    // After the first track of the run: the run is split around the moved track.
    let run: Vec<_> = tied.iter().filter(|id| t[1..4].contains(id)).collect();
    let mut expected = tied.clone();
    expected.retain(|id| *id != t[5]);
    let at = expected.iter().position(|id| id == run[0]).unwrap() + 1;
    expected.insert(at, t[5].clone());
    a.move_tracks_in_tag(&tag, &t[5..], &Placement::After(run[0].clone()))
        .await
        .unwrap();
    assert_eq!(tag_order(&a, &tag).await, expected);
}

#[tokio::test]
async fn missing_metadata_remains_browsable_without_changing_track_metadata() {
    use tape_core::{AlbumQuery, ArtistQuery};
    let catalog = memory_catalog(LAPTOP).await;
    let mut missing = new_track("Untitled album track", "", 201);
    missing.album = None;
    missing.artist = " ".into();
    let mut blank = new_track("Blank album track", "   ", 202);
    blank.artist = " ".into();
    let other_artist = new_track("Another artist", "", 203);
    let ids = catalog
        .register_tracks(vec![missing, blank, other_artist])
        .await
        .unwrap();
    let cover = BlobId([222; 32]);
    catalog
        .set_cover_arts(vec![(ids[0].clone(), cover, 500)])
        .await
        .unwrap();
    let groups = catalog.album_groups(AlbumGroupQuery::new()).await.unwrap();
    assert_eq!(groups.len(), 2);
    assert!(groups.iter().all(|group| group.title == "Unknown album"));
    let unknown = groups
        .iter()
        .find(|group| group.artist_name.as_deref() == Some("Unknown artist"))
        .unwrap();
    let album_id = unknown.album_id.clone();
    assert_eq!(unknown.track_count, 2);
    assert_eq!(unknown.cover_art, Some(cover));
    assert_eq!(
        catalog.count_album_groups(&TrackFilter::All).await.unwrap(),
        2
    );
    assert_eq!(catalog.albums(AlbumQuery::new()).await.unwrap().len(), 2);
    assert_eq!(
        catalog.album(&album_id).await.unwrap().unwrap().title,
        "Unknown album"
    );
    assert_eq!(
        catalog
            .count_tracks(TrackFilter::album(album_id.clone()))
            .await
            .unwrap(),
        2
    );
    // Many albums are one `IN`, not an `OR` deeper than SQLite allows;
    // no album is no track; an unrestricted alternative is every track.
    let many: Vec<_> = std::iter::once(album_id.clone())
        .chain((0..2000).map(|i| tape_core::AlbumId(format!("none-{i}"))))
        .collect();
    let count = |filter| catalog.count_tracks(filter);
    assert_eq!(count(TrackFilter::Albums(many)).await.unwrap(), 2);
    assert_eq!(count(TrackFilter::Albums(Vec::new())).await.unwrap(), 0);
    assert_eq!(count(TrackFilter::or(Vec::new())).await.unwrap(), 0);
    let all = count(TrackFilter::All).await.unwrap();
    assert_eq!(
        count(TrackFilter::or(vec![
            TrackFilter::All,
            TrackFilter::or(Vec::new())
        ]))
        .await
        .unwrap(),
        all
    );
    assert_eq!(
        catalog
            .album_files(std::slice::from_ref(&album_id))
            .await
            .unwrap()[&album_id]
            .tracks,
        2
    );
    let artists = catalog.artists(ArtistQuery::new()).await.unwrap();
    let artist = artists
        .iter()
        .find(|artist| artist.name == "Unknown artist")
        .unwrap();
    assert_eq!(
        catalog
            .count_tracks(TrackFilter::artist(artist.id.clone()))
            .await
            .unwrap(),
        2
    );
    let raw = catalog
        .tracks(TrackQuery::new().filter(TrackFilter::Ids(vec![ids[0].clone()])))
        .await
        .unwrap();
    assert_eq!(raw[0].album, None);
    assert_eq!(raw[0].artist, " ");
    let tag = catalog.create_tag("selected").await.unwrap();
    catalog.add_tag_to_tracks(&tag, &ids[..1]).await.unwrap();
    let filtered = catalog
        .album_groups(AlbumGroupQuery::new().tracks_matching(TrackFilter::has_tag(tag.clone())))
        .await
        .unwrap();
    assert_eq!(filtered.len(), 1);
    assert_eq!(filtered[0].track_count, 1);
    assert_eq!(
        catalog
            .count_album_groups(&TrackFilter::has_tag(tag))
            .await
            .unwrap(),
        1
    );
}

#[tokio::test]
async fn blank_artist_variants_share_one_browsing_identity() {
    use tape_core::ArtistQuery;
    let catalog = memory_catalog(LAPTOP).await;
    let mut tracks = Vec::new();
    for (index, artist) in [" ", "  ", "\t"].into_iter().enumerate() {
        let mut track = new_track("Missing artist", "", 220 + index as u8);
        track.artist = artist.into();
        track.album = None;
        // An empty album-artist field also resolves to the same unknown identity.
        track.album_artist = Some(String::new());
        tracks.push(track);
    }
    let mut named = new_track("Real named artist", "", 223);
    named.artist = "Unknown artist".into();
    named.album = None;
    tracks.push(named);
    let ids = catalog.register_tracks(tracks).await.unwrap();
    let cover = BlobId([224; 32]);
    catalog
        .set_cover_arts(vec![(ids[1].clone(), cover, 50)])
        .await
        .unwrap();
    let artists = catalog.artists(ArtistQuery::new()).await.unwrap();
    assert_eq!(artists.len(), 2);
    assert!(artists.iter().all(|artist| artist.name == "Unknown artist"));
    let unknown = artists
        .iter()
        .find(|artist| artist.id.0 == "unknown-artist")
        .unwrap();
    let named = artists
        .iter()
        .find(|artist| artist.id.0 == "artist:Unknown artist")
        .unwrap();
    assert_eq!(
        catalog.artist(&unknown.id).await.unwrap().unwrap().id,
        unknown.id
    );
    assert_eq!(
        catalog
            .count_tracks(TrackFilter::artist(unknown.id.clone()))
            .await
            .unwrap(),
        3
    );
    assert_eq!(
        catalog
            .count_tracks(TrackFilter::artist(named.id.clone()))
            .await
            .unwrap(),
        1
    );
    assert_eq!(
        catalog
            .artist_files(std::slice::from_ref(&unknown.id))
            .await
            .unwrap()[&unknown.id]
            .tracks,
        3
    );
    let rows = catalog
        .track_view_rows(TrackQuery::new().filter(TrackFilter::artist(unknown.id.clone())))
        .await
        .unwrap();
    assert_eq!(rows.len(), 3);
    assert!(
        rows.iter()
            .all(|row| row.artist_id.as_ref() == Some(&unknown.id)
                && row.album_id == rows[0].album_id)
    );
    let album = rows[0].album_id.clone();
    assert_eq!(
        catalog
            .album_files(std::slice::from_ref(&album))
            .await
            .unwrap()[&album]
            .tracks,
        3
    );
    let groups = catalog.album_groups(AlbumGroupQuery::new()).await.unwrap();
    assert_eq!(groups.len(), 2);
    let group = groups.iter().find(|group| group.album_id == album).unwrap();
    assert_eq!(group.cover_art, Some(cover));
    assert_eq!(group.artist_id.as_ref(), Some(&unknown.id));
    let mut cursor = catalog
        .track_id_rows(TrackQuery::new().filter(TrackFilter::album(album.clone())))
        .await
        .unwrap();
    let mut played = 0;
    while cursor.next().await.unwrap().is_some() {
        played += 1;
    }
    assert_eq!(played, 3);
    let tag = catalog.create_tag("one variant").await.unwrap();
    catalog.add_tag_to_tracks(&tag, &ids[1..2]).await.unwrap();
    let filtered = catalog
        .artists(ArtistQuery {
            filter: TrackFilter::has_tag(tag),
            ..ArtistQuery::new()
        })
        .await
        .unwrap();
    assert_eq!(filtered.len(), 1);
    assert_eq!(filtered[0].id, unknown.id);
    assert_eq!(catalog.track(&ids[2]).await.unwrap().unwrap().artist, "\t");
    for id in &ids[..3] {
        catalog
            .set_track_field(id, TrackValue::Album("Named album".into()))
            .await
            .unwrap();
    }
    let known_groups = catalog.album_groups(AlbumGroupQuery::new()).await.unwrap();
    let known = known_groups
        .iter()
        .find(|group| group.title == "Named album")
        .unwrap();
    assert_eq!(known.track_count, 3);
    assert_eq!(known.artist_id.as_ref(), Some(&unknown.id));
    let found = catalog.search("Named album", 20).await.unwrap();
    let albums = found_albums(&found);
    assert_eq!(albums.len(), 1);
    assert_eq!(albums[0].id, known.album_id);
    assert!(
        found_tracks(&found)
            .iter()
            .filter(|track| ids[..3].contains(&track.id))
            .all(|track| track.album_id == known.album_id)
    );
    let album = known.album_id.clone();
    catalog.rebuild().await.unwrap();
    assert_eq!(
        catalog
            .count_tracks(TrackFilter::album(album))
            .await
            .unwrap(),
        3
    );
}

#[tokio::test]
async fn virtual_albums_keep_loose_artwork_and_edit_navigation_correct() {
    use tape_catalog::TrackEdit;
    let catalog = memory_catalog(LAPTOP).await;
    let mut tracks = Vec::new();
    for (index, album) in [
        None,
        Some("\t\n\r"),
        Some("Named album"),
        Some("Named album"),
        Some("\u{a0}"),
    ]
    .into_iter()
    .enumerate()
    {
        let mut track = new_track(&format!("Artwork track {index}"), "", 230 + index as u8);
        track.album = album.map(str::to_owned);
        track.artist = if index == 3 { "\t".into() } else { " ".into() };
        tracks.push(track);
    }
    let ids = catalog.register_tracks(tracks).await.unwrap();
    let loose_cover = BlobId([240; 32]);
    let album_cover = BlobId([241; 32]);
    catalog
        .set_cover_arts(vec![
            (ids[0].clone(), loose_cover, 20),
            (ids[2].clone(), album_cover, 30),
        ])
        .await
        .unwrap();
    let rows = catalog.track_view_rows(TrackQuery::new()).await.unwrap();
    let row = |index: usize| rows.iter().find(|row| row.track_id == ids[index]).unwrap();
    assert_eq!(row(0).album_id, row(1).album_id);
    assert_eq!(row(0).artwork_blob_id, Some(loose_cover));
    assert_eq!(
        row(1).artwork_blob_id,
        None,
        "loose tracks must not borrow unrelated artwork"
    );
    assert_eq!(row(1).album_title, "Unknown album");
    assert_eq!(row(2).album_id, row(3).album_id);
    assert_eq!(
        row(3).artwork_blob_id,
        Some(album_cover),
        "named albums still share artwork"
    );
    assert_ne!(
        row(4).album_id,
        row(0).album_id,
        "nonbreaking space is a literal name under the shared whitespace rule"
    );
    let found = catalog.search("artwork", 20).await.unwrap();
    let tracks = found_tracks(&found);
    for (index, id) in ids.iter().take(2).enumerate() {
        let found = tracks.iter().find(|track| &track.id == id).unwrap();
        assert_eq!(found.album_id, row(index).album_id);
        assert!(catalog.album(&found.album_id).await.unwrap().is_some());
    }
    let result = catalog
        .edit_tracks(vec![TrackEdit {
            track: ids[2].clone(),
            field: TrackField::Album,
            before: Some(TrackValue::Album("Named album".into())),
            after: None,
        }])
        .await
        .unwrap();
    assert_eq!(result.written, 1);
    let raw = catalog.track(&ids[2]).await.unwrap().unwrap();
    assert_eq!(raw.album, None);
    assert_eq!(raw.album_id, row(0).album_id);
    assert!(catalog.album(&raw.album_id).await.unwrap().is_some());
}

#[tokio::test]
async fn browsing_keys_are_projected_with_metadata_and_survive_replay() {
    let catalog = memory_catalog(LAPTOP).await;
    let mut track = new_track("Projected keys", "unused", 245);
    track.artist = "\t".into();
    track.album = None;
    track.album_artist = Some(" ".into());
    let id = catalog
        .register_tracks(vec![track])
        .await
        .unwrap()
        .remove(0);
    let initial = catalog.track(&id).await.unwrap().unwrap();
    assert_eq!(initial.artist, "\t");
    assert_eq!(initial.album, None);
    assert_eq!(initial.artist_id.0, "unknown-artist");
    assert_eq!(
        initial.album_id.0,
        "unknown-album:756E6B6E6F776E2D617274697374"
    );
    let stored = |catalog: Catalog, id: tape_core::TrackId| async move {
        let mut rows = catalog
            .connection_for_tests()
            .query(
                "SELECT artist_id, album_id, album_artist_id FROM tracks WHERE id = ?1",
                [id.0],
            )
            .await
            .unwrap();
        let row = rows.next().await.unwrap().unwrap();
        (
            row.get::<String>(0).unwrap(),
            row.get::<String>(1).unwrap(),
            row.get::<Option<String>>(2).unwrap(),
        )
    };
    assert_eq!(
        stored(catalog.clone(), id.clone()).await,
        (
            initial.artist_id.0,
            initial.album_id.0,
            Some("unknown-artist".into())
        )
    );
    catalog
        .set_track_field(&id, TrackValue::Artist("Named".into()))
        .await
        .unwrap();
    // An explicit blank album artist still owns the album's credit.
    assert_eq!(
        catalog.track(&id).await.unwrap().unwrap().album_id.0,
        "unknown-album:756E6B6E6F776E2D617274697374"
    );
    catalog
        .clear_track_field(&id, TrackField::AlbumArtist)
        .await
        .unwrap();
    assert_eq!(
        stored(catalog.clone(), id.clone()).await,
        (
            "artist:Named".into(),
            "unknown-album:6172746973743A4E616D6564".into(),
            None
        )
    );
    catalog
        .set_track_field(&id, TrackValue::Album("Record".into()))
        .await
        .unwrap();
    assert_eq!(
        catalog.track(&id).await.unwrap().unwrap().album_id.0,
        "Named\0Record"
    );
    catalog
        .set_track_field(&id, TrackValue::Artist("\r".into()))
        .await
        .unwrap();
    assert_eq!(
        catalog.track(&id).await.unwrap().unwrap().album_id.0,
        "unknown-artist-album:5265636F7264"
    );
    catalog
        .set_track_field(&id, TrackValue::Album(" \r\n".into()))
        .await
        .unwrap();
    let before = stored(catalog.clone(), id.clone()).await;
    assert_eq!(before.1, "unknown-album:756E6B6E6F776E2D617274697374");
    assert_eq!(
        catalog.count_album_groups(&TrackFilter::All).await.unwrap(),
        1
    );
    let snapshot_before = snapshot(&catalog).await;
    catalog.rebuild().await.unwrap();
    assert_eq!(stored(catalog.clone(), id.clone()).await, before);
    assert_eq!(snapshot(&catalog).await, snapshot_before);
    let peer = empty_catalog(PHONE).await;
    sync(&catalog, &peer).await;
    assert_eq!(stored(peer.clone(), id).await, before);
    assert_eq!(snapshot(&peer).await, snapshot_before);
}

#[tokio::test]
async fn unknown_albums_sort_by_their_displayed_title() {
    use tape_core::{AlbumQuery, AlbumSort, AlbumSortOrder};
    let catalog = memory_catalog(LAPTOP).await;
    let mut missing = new_track("Loose", "", 248);
    missing.album = None;
    let ids = catalog
        .register_tracks(vec![
            new_track("First", "A", 246),
            new_track("Last", "Z", 247),
            missing,
        ])
        .await
        .unwrap();
    let titles: Vec<_> = catalog
        .albums(AlbumQuery::new())
        .await
        .unwrap()
        .into_iter()
        .map(|album| album.title)
        .collect();
    assert_eq!(titles, ["A", "Unknown album", "Z"]);
    assert_eq!(
        catalog
            .albums(AlbumQuery::new().offset(1).limit(1))
            .await
            .unwrap()[0]
            .title,
        "Unknown album"
    );
    let tag = catalog.create_tag("all").await.unwrap();
    catalog.add_tag_to_tracks(&tag, &ids).await.unwrap();
    for filter in [TrackFilter::All, TrackFilter::has_tag(tag)] {
        let query = AlbumGroupQuery {
            track_filter: filter,
            sort: vec![AlbumSortOrder::new(AlbumSort::Title, true)],
            limit: Some(1),
            offset: Some(1),
        };
        assert_eq!(
            catalog.album_groups(query).await.unwrap()[0].title,
            "Unknown album"
        );
    }
}

#[tokio::test]
async fn unsupported_schema_versions_are_rejected_without_mutating_the_database() {
    for unsupported in ["28", "33"] {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("catalog.db");
        let catalog = Catalog::create(common::config(LAPTOP, &path))
            .await
            .unwrap();
        catalog
            .connection_for_tests()
            .execute(
                "UPDATE schema_meta SET value = ?1 WHERE key = 'catalog_schema_version'",
                [unsupported],
            )
            .await
            .unwrap();
        drop(catalog);
        match Catalog::open(&path).await {
            Err(CatalogError::Schema(message)) => {
                assert!(message.contains("expected 32"), "got: {message}");
            }
            _ => panic!("schema {unsupported} must be rejected"),
        }
        let db = turso::Builder::new_local(path.to_str().unwrap())
            .build()
            .await
            .unwrap();
        let conn = db.connect().unwrap();
        let mut rows = conn
            .query(
                "SELECT value FROM schema_meta WHERE key = 'catalog_schema_version'",
                (),
            )
            .await
            .unwrap();
        let stored: String = rows.next().await.unwrap().unwrap().get(0).unwrap();
        assert_eq!(stored, unsupported);
    }
}

#[tokio::test]
async fn schema_29_catalog_migrates_to_32_on_open() {
    let dir = tempfile::tempdir().unwrap();
    let fresh_path = dir.path().join("fresh.db");
    let fresh = Catalog::create(common::config(LAPTOP, &fresh_path))
        .await
        .unwrap();
    let mut fresh_schema_rows = fresh
        .connection_for_tests()
        .query(
            "SELECT type, name, sql FROM sqlite_schema \
             WHERE name IN ('artist_images', 'idx_artist_image_blob', 'idx_artist_banner_blob') \
             ORDER BY type, name",
            (),
        )
        .await
        .unwrap();
    let mut expected_ddl = Vec::new();
    while let Some(row) = fresh_schema_rows.next().await.unwrap() {
        expected_ddl.push((
            row.get::<String>(0).unwrap(),
            row.get::<String>(1).unwrap(),
            row.get::<String>(2).unwrap(),
        ));
    }
    assert_eq!(expected_ddl.len(), 3);
    drop(fresh_schema_rows);
    drop(fresh);

    let path = dir.path().join("catalog_v29.db");
    let catalog = Catalog::create(common::config(LAPTOP, &path))
        .await
        .unwrap();
    let track = catalog
        .register_tracks(vec![new_track("One More Time", "Discovery", 1)])
        .await
        .unwrap()
        .remove(0);
    let tag = catalog.create_tag("french house").await.unwrap();
    catalog
        .add_tag_to_tracks(&tag, std::slice::from_ref(&track))
        .await
        .unwrap();
    let artist = ArtistId("artist:Daft Punk".into());
    catalog
        .record_search_history(&tape_catalog::SearchItem::Artist(artist.clone()))
        .await
        .unwrap();

    // Simulate an existing schema 29 catalog from before artist_images existed.
    catalog
        .connection_for_tests()
        .execute("DROP TABLE artist_images", ())
        .await
        .unwrap();
    catalog
        .connection_for_tests()
        .execute(
            "UPDATE schema_meta SET value = '29' WHERE key = 'catalog_schema_version'",
            (),
        )
        .await
        .unwrap();
    drop(catalog);

    // Opening upgrades the database in place at startup.
    let migrated = Catalog::open(&path).await.unwrap();

    let mut version_rows = migrated
        .connection_for_tests()
        .query(
            "SELECT value FROM schema_meta WHERE key = 'catalog_schema_version'",
            (),
        )
        .await
        .unwrap();
    let version: String = version_rows.next().await.unwrap().unwrap().get(0).unwrap();
    assert_eq!(version, "32");
    drop(version_rows);

    let mut migrated_schema_rows = migrated
        .connection_for_tests()
        .query(
            "SELECT type, name, sql FROM sqlite_schema \
             WHERE name IN ('artist_images', 'idx_artist_image_blob', 'idx_artist_banner_blob') \
             ORDER BY type, name",
            (),
        )
        .await
        .unwrap();
    let mut actual_ddl = Vec::new();
    while let Some(row) = migrated_schema_rows.next().await.unwrap() {
        actual_ddl.push((
            row.get::<String>(0).unwrap(),
            row.get::<String>(1).unwrap(),
            row.get::<String>(2).unwrap(),
        ));
    }
    drop(migrated_schema_rows);
    assert_eq!(actual_ddl, expected_ddl);

    // Existing data survived intact.
    assert_eq!(migrated.count_tracks(TrackFilter::All).await.unwrap(), 1);
    assert_eq!(migrated.tags(TagQuery::default()).await.unwrap().len(), 1);
    assert!(matches!(
        migrated.search_history().await.unwrap().as_slice(),
        [tape_catalog::SearchResult::Artist(found)] if found.id == artist
    ));

    // New artist-image writes and pooled reads work immediately on the migrated handle.
    let avatar = BlobId([99; 32]);
    let banner = BlobId([100; 32]);
    migrated
        .write(vec![
            OperationKind::SetArtistImage {
                artist: artist.clone(),
                image: Some(ops::Cover {
                    blob: avatar,
                    size: 777,
                }),
            },
            OperationKind::SetArtistBanner {
                artist: artist.clone(),
                image: Some(ops::Cover {
                    blob: banner,
                    size: 888,
                }),
            },
        ])
        .await
        .unwrap();
    let expected = tape_catalog::ArtistImages {
        image: Some(avatar),
        banner: Some(banner),
    };
    assert_eq!(
        migrated
            .artist_images_by_ids(std::slice::from_ref(&artist))
            .await
            .unwrap()[&artist],
        expected
    );
    assert_eq!(migrated.covers().await.unwrap().len(), 2);
    assert_eq!(
        migrated.used_among(&[avatar, banner]).await.unwrap().len(),
        2
    );
    assert_eq!(
        migrated.file_titles(&[avatar]).await.unwrap()[&avatar],
        "Daft Punk"
    );

    // Rebuild and reopen keep the migrated schema and data consistent.
    migrated.rebuild().await.unwrap();
    assert_eq!(
        migrated
            .artist_images_by_ids(std::slice::from_ref(&artist))
            .await
            .unwrap()[&artist],
        expected
    );
    drop(migrated);

    let reopened = Catalog::open(&path).await.unwrap();
    assert_eq!(
        reopened
            .artist_images_by_ids(std::slice::from_ref(&artist))
            .await
            .unwrap()[&artist],
        expected
    );
    assert_eq!(reopened.count_tracks(TrackFilter::All).await.unwrap(), 1);
}

#[tokio::test]
async fn schema_30_catalog_migrates_to_32_and_preserves_existing_artist_images() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("catalog_v30.db");
    let catalog = Catalog::create(common::config(LAPTOP, &path))
        .await
        .unwrap();
    catalog
        .register_tracks(vec![new_track("One More Time", "Discovery", 1)])
        .await
        .unwrap();
    let artist = ArtistId("artist:Daft Punk".into());
    let avatar = BlobId([77; 32]);
    catalog
        .write(vec![OperationKind::SetArtistImage {
            artist: artist.clone(),
            image: Some(ops::Cover {
                blob: avatar,
                size: 512,
            }),
        }])
        .await
        .unwrap();

    // Downgrade artist_images to the 4-column schema 30 layout while keeping its row.
    let conn = catalog.connection_for_tests();
    let mut rows = conn
        .query(
            "SELECT artist_id, image_blob_id, image_size, image_v FROM artist_images",
            (),
        )
        .await
        .unwrap();
    let row = rows.next().await.unwrap().unwrap();
    let saved_id: String = row.get(0).unwrap();
    let saved_blob: Option<String> = row.get(1).unwrap();
    let saved_size: Option<i64> = row.get(2).unwrap();
    let saved_v: Vec<u8> = row.get(3).unwrap();
    drop(rows);
    conn.execute("DROP TABLE artist_images", ()).await.unwrap();
    conn.execute(
        "CREATE TABLE artist_images (artist_id TEXT NOT NULL, image_blob_id TEXT, image_size INTEGER, image_v BLOB NOT NULL, PRIMARY KEY (artist_id))",
        (),
    )
    .await
    .unwrap();
    conn.execute(
        "CREATE INDEX idx_artist_image_blob ON artist_images (image_blob_id)",
        (),
    )
    .await
    .unwrap();
    conn.execute(
        "INSERT INTO artist_images (artist_id, image_blob_id, image_size, image_v) VALUES (?1, ?2, ?3, ?4)",
        turso::params![saved_id, saved_blob, saved_size, saved_v],
    )
    .await
    .unwrap();
    conn.execute(
        "UPDATE schema_meta SET value = '30' WHERE key = 'catalog_schema_version'",
        (),
    )
    .await
    .unwrap();
    drop(catalog);

    let migrated = Catalog::open(&path).await.unwrap();
    assert_eq!(
        migrated
            .artist_images_by_ids(std::slice::from_ref(&artist))
            .await
            .unwrap()[&artist],
        tape_catalog::ArtistImages {
            image: Some(avatar),
            banner: None,
        }
    );
    let banner = BlobId([78; 32]);
    migrated
        .write(vec![OperationKind::SetArtistBanner {
            artist: artist.clone(),
            image: Some(ops::Cover {
                blob: banner,
                size: 1024,
            }),
        }])
        .await
        .unwrap();
    assert_eq!(
        migrated
            .artist_images_by_ids(std::slice::from_ref(&artist))
            .await
            .unwrap()[&artist],
        tape_catalog::ArtistImages {
            image: Some(avatar),
            banner: Some(banner),
        }
    );
    migrated.rebuild().await.unwrap();
    assert_eq!(
        migrated
            .artist_images_by_ids(std::slice::from_ref(&artist))
            .await
            .unwrap()[&artist],
        tape_catalog::ArtistImages {
            image: Some(avatar),
            banner: Some(banner),
        }
    );
}

#[tokio::test]
async fn schema_31_catalog_migrates_to_32_and_backfills_listens() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("catalog_v31.db");
    let catalog = Catalog::create(common::config(LAPTOP, &path))
        .await
        .unwrap();
    let played = catalog
        .register_tracks(vec![new_track("One More Time", "Discovery", 1)])
        .await
        .unwrap()
        .remove(0);
    let unplayed = catalog
        .register_tracks(vec![new_track("Aerodynamic", "Discovery", 2)])
        .await
        .unwrap()
        .remove(0);
    catalog.record_play(&played, 2, 180).await.unwrap();
    catalog.record_play(&played, 3, 210).await.unwrap();
    catalog.record_play(&played, 0, 30).await.unwrap();

    // Simulate a schema 31 catalog: no `tracks.listens` column and no `idx_tracks_listens`.
    let conn = catalog.connection_for_tests();
    conn.execute_batch(
        "DROP VIEW albums;
         DROP VIEW artists;
         DROP VIEW artist_files;
         DROP INDEX idx_tracks_listens;
         ALTER TABLE tracks DROP COLUMN listens;
         UPDATE schema_meta SET value = '31' WHERE key = 'catalog_schema_version';",
    )
    .await
    .unwrap();
    // Recreate the materialized views just as a real schema 31 database has them.
    conn.execute_batch(
        "CREATE MATERIALIZED VIEW albums AS
         SELECT album_id AS id,
                COALESCE(MIN(CASE WHEN trim(album, ' ' || char(9) || char(10) || char(13)) = '' THEN NULL ELSE album END), 'Unknown album') AS title,
                COALESCE(album_artist_id, artist_id) AS artist_id,
                MIN(CASE WHEN COALESCE(album_artist_id, artist_id) = 'unknown-artist' THEN 'Unknown artist' ELSE COALESCE(album_artist, artist) END) AS artist,
                COALESCE(MIN(CASE WHEN album_artist IS NOT NULL THEN album_artist_sort_override
                                  WHEN artist_sort_name IS NOT NULL THEN artist_sort END),
                         MIN(COALESCE(album_artist_sort, artist_sort))) AS artist_sort,
                MIN(year) AS year,
                MIN(created_at_ms) AS created_at_ms,
                COUNT(*) AS tracks,
                SUM(duration_seconds) AS duration,
                SUM(CASE WHEN availability = 'local' THEN 1 ELSE 0 END) AS local_tracks,
                SUM(size) AS bytes,
                SUM(CASE WHEN availability = 'local' THEN size ELSE 0 END) AS local_bytes
         FROM tracks
         GROUP BY album_id, COALESCE(album_artist_id, artist_id);
         CREATE MATERIALIZED VIEW artists AS
         SELECT id, name, COALESCE(MIN(explicit_sort), MIN(sort_name)) AS sort_name FROM (
         SELECT artist_id AS id, CASE WHEN artist_id = 'unknown-artist' THEN 'Unknown artist' ELSE artist END AS name, artist_sort AS sort_name, CASE WHEN artist_sort_name IS NOT NULL THEN artist_sort END AS explicit_sort FROM tracks
         UNION
         SELECT album_artist_id, CASE WHEN album_artist_id = 'unknown-artist' THEN 'Unknown artist' ELSE album_artist END, album_artist_sort, album_artist_sort_override FROM tracks
         WHERE album_artist_id IS NOT NULL
         ) GROUP BY id, name;
         CREATE MATERIALIZED VIEW artist_files AS
         SELECT artist_id AS id, COUNT(*) AS tracks,
                SUM(CASE WHEN availability = 'local' THEN 1 ELSE 0 END) AS local_tracks,
                SUM(size) AS bytes,
                SUM(CASE WHEN availability = 'local' THEN size ELSE 0 END) AS local_bytes
         FROM tracks
         GROUP BY artist_id;",
    )
    .await
    .unwrap();
    drop(catalog);

    let migrated = Catalog::open(&path).await.unwrap();
    let mut version_rows = migrated
        .connection_for_tests()
        .query(
            "SELECT value FROM schema_meta WHERE key = 'catalog_schema_version'",
            (),
        )
        .await
        .unwrap();
    let version: String = version_rows.next().await.unwrap().unwrap().get(0).unwrap();
    assert_eq!(version, "32");
    drop(version_rows);

    let mut idx_rows = migrated
        .connection_for_tests()
        .query(
            "SELECT 1 FROM sqlite_schema WHERE type = 'index' AND name = 'idx_tracks_listens'",
            (),
        )
        .await
        .unwrap();
    assert!(idx_rows.next().await.unwrap().is_some());
    drop(idx_rows);

    assert_eq!(migrated.track(&played).await.unwrap().unwrap().listen_count, 5);
    assert_eq!(migrated.track(&unplayed).await.unwrap().unwrap().listen_count, 0);
    let rows = migrated
        .track_view_rows(TrackQuery::new())
        .await
        .unwrap();
    let row_counts: std::collections::HashMap<_, _> = rows
        .into_iter()
        .map(|row| (row.track_id, row.listen_count))
        .collect();
    assert_eq!(row_counts[&played], 5);
    assert_eq!(row_counts[&unplayed], 0);
    assert_eq!(migrated.count_album_groups(&TrackFilter::All).await.unwrap(), 1);
    assert_eq!(migrated.count_artists(&TrackFilter::All).await.unwrap(), 1);

    // Subsequent plays update the projected count, and rebuild preserves it.
    migrated.record_play(&played, 2, 100).await.unwrap();
    assert_eq!(migrated.track(&played).await.unwrap().unwrap().listen_count, 7);
    migrated.rebuild().await.unwrap();
    assert_eq!(migrated.track(&played).await.unwrap().unwrap().listen_count, 7);
    assert_eq!(migrated.track(&unplayed).await.unwrap().unwrap().listen_count, 0);
}

#[tokio::test]
async fn corrupt_schema_29_catalog_is_rejected_without_mutating() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("corrupt_v29.db");
    let catalog = Catalog::create(common::config(LAPTOP, &path))
        .await
        .unwrap();
    catalog
        .connection_for_tests()
        .execute("DROP TABLE artist_images", ())
        .await
        .unwrap();
    catalog
        .connection_for_tests()
        .execute("DROP TABLE plays", ())
        .await
        .unwrap();
    catalog
        .connection_for_tests()
        .execute(
            "UPDATE schema_meta SET value = '29' WHERE key = 'catalog_schema_version'",
            (),
        )
        .await
        .unwrap();
    drop(catalog);

    match Catalog::open(&path).await {
        Err(CatalogError::Schema(message)) => {
            assert!(message.contains("plays"), "got: {message}");
        }
        _ => panic!("corrupt schema 29 catalog must fail with Schema error"),
    }

    let db = turso::Builder::new_local(path.to_str().unwrap())
        .build()
        .await
        .unwrap();
    let conn = db.connect().unwrap();
    let mut version_rows = conn
        .query(
            "SELECT value FROM schema_meta WHERE key = 'catalog_schema_version'",
            (),
        )
        .await
        .unwrap();
    let stored: String = version_rows.next().await.unwrap().unwrap().get(0).unwrap();
    assert_eq!(stored, "29");
    let mut table_rows = conn
        .query(
            "SELECT 1 FROM sqlite_schema WHERE type = 'table' AND name = 'artist_images'",
            (),
        )
        .await
        .unwrap();
    assert!(table_rows.next().await.unwrap().is_none());
}

#[tokio::test]
async fn tag_names_longer_than_64_characters_are_refused() {
    let catalog = memory_catalog(LAPTOP).await;
    catalog.create_tag("é".repeat(64)).await.unwrap();
    assert!(catalog.create_tag("é".repeat(65)).await.is_err());
    // The table refuses it too, whatever writes it.
    let insert = |name: String| {
        format!(
            "INSERT INTO tags (id, name, name_v, display_name, description_v, image_v, last_used) \
             VALUES ('{}', '{name}', x'', '{name}', x'', x'', 0)",
            name.len()
        )
    };
    let connection = catalog.connection_for_tests();
    // Characters, not bytes: 64 four-byte characters fit.
    connection
        .execute(&insert("🌿".repeat(64)), ())
        .await
        .unwrap();
    assert!(
        connection
            .execute(&insert("🌿".repeat(65)), ())
            .await
            .is_err()
    );
}

#[tokio::test]
async fn readers_see_metadata_and_browsing_keys_from_one_committed_version() {
    let catalog = memory_catalog(LAPTOP).await;
    let id = catalog
        .register_tracks(vec![new_track("Concurrent", "Record", 249)])
        .await
        .unwrap()
        .remove(0);
    let writer = catalog.clone();
    let written = id.clone();
    let task = tokio::spawn(async move {
        for artist in ["Named", "\t"].into_iter().cycle().take(30) {
            writer
                .set_track_field(&written, TrackValue::Artist(artist.into()))
                .await
                .unwrap();
        }
    });
    for _ in 0..40 {
        let track = catalog.track(&id).await.unwrap().unwrap();
        let (artist, album) = if track.artist == "\t" {
            (
                "unknown-artist".to_owned(),
                "unknown-artist-album:5265636F7264".to_owned(),
            )
        } else {
            (
                format!("artist:{}", track.artist),
                format!("{}\0Record", track.artist),
            )
        };
        assert_eq!(track.artist_id.0, artist);
        assert_eq!(track.album_id.0, album);
    }
    task.await.unwrap();
}

#[tokio::test]
async fn names_sort_without_their_article_and_the_the_is_ordinary() {
    let catalog = memory_catalog(LAPTOP).await;
    let by = |artist: &str, title: &str, blob: u8| NewTrack {
        artist: artist.into(),
        album_artist: Some(artist.into()),
        artist_sort_name: None,
        album_artist_sort_name: None,
        ..new_track(title, title, blob)
    };
    catalog
        .register_tracks(vec![
            by("The The", "Infected", 1),
            by("The Cure", "Faith", 2),
            by("Abba", "Arrival", 3),
        ])
        .await
        .unwrap();
    let artists: Vec<String> = catalog
        .artists(tape_core::ArtistQuery::new())
        .await
        .unwrap()
        .into_iter()
        .map(|artist| artist.name)
        .collect();
    assert_eq!(artists, ["Abba", "The Cure", "The The"]);
    let tracks = catalog
        .tracks(TrackQuery::new().sort([TrackSort::Artist]))
        .await
        .unwrap();
    let artists_of_tracks: Vec<&str> = tracks.iter().map(|t| t.artist.as_str()).collect();
    assert_eq!(artists_of_tracks, ["Abba", "The Cure", "The The"]);
    let mut by_artist = AlbumGroupQuery::new();
    by_artist.sort = vec![tape_core::AlbumSortOrder::new(
        tape_core::AlbumSort::Artist,
        true,
    )];
    let albums: Vec<String> = catalog
        .album_groups(by_artist)
        .await
        .unwrap()
        .into_iter()
        .map(|album| album.title)
        .collect();
    assert_eq!(albums, ["Arrival", "Faith", "Infected"]);

    // The rest of what reads such a name: pages, files, search.
    let the_the = ArtistId("artist:The The".into());
    let rows = catalog
        .track_view_rows(TrackQuery::new().filter(TrackFilter::artist(the_the.clone())))
        .await
        .unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(
        catalog.artist(&the_the).await.unwrap().unwrap().name,
        "The The"
    );
    assert_eq!(catalog.artist_files(&[the_the]).await.unwrap().len(), 1);
    for text in ["the", "the the", "The The", "t", "the cure"] {
        catalog.search(text, 50).await.unwrap();
    }
    let found = catalog.search("the the", 50).await.unwrap();
    assert_eq!(found_tracks(&found)[0].title, "Infected");
}

/// The first three tracks have a tag,
/// two are on this device.
async fn catalog_to_rail() -> (Catalog, tape_core::TagId) {
    let catalog = memory_catalog(LAPTOP).await;
    let named = |title: &str, artist: &str, album: &str, year: Option<u32>, blob: u8| {
        let mut track = new_track(title, album, blob);
        track.artist = artist.into();
        track.year = year;
        track
    };
    let tracks = catalog
        .register_tracks(vec![
            named("banana", "The Cure", "Wish", Some(1999), 1),
            named("Apple", "Abba", "Arrival", Some(1999), 2),
            named("avocado", "Émile", "Arrival", None, 3),
            named("99 Luftballons", "99 Posse", "Wish", Some(1980), 4),
            named("Émile", "abba", "Cats", Some(1980), 5),
            named("(intro)", "Cat Power", "Cats", Some(2001), 6),
            named("Zed", "Zaz", "Zed", Some(2010), 7),
            named("Encore", "The Cure", "Wish", Some(2002), 8),
        ])
        .await
        .unwrap();
    catalog
        .acquired_files(vec![blob(1), blob(4)])
        .await
        .unwrap();
    let tag = catalog.create_tag("Evening").await.unwrap();
    catalog.add_tag_to_tracks(&tag, &tracks[..3]).await.unwrap();
    (catalog, tag)
}

#[tokio::test]
async fn track_listing_shows_the_year_it_sorts_by() {
    let (catalog, _) = catalog_to_rail().await;
    for (sort, expected) in [(TrackSort::AlbumYear, 1999), (TrackSort::Year, 2002)] {
        let rows = catalog
            .track_view_rows(TrackQuery::new().sort([sort]))
            .await
            .unwrap();
        let encore = rows.iter().find(|row| row.title == "Encore").unwrap();
        assert_eq!(encore.year, Some(expected));
    }
}

#[tokio::test]
async fn album_year_tracks_membership_edits_deletes_and_rebuild() {
    let catalog = memory_catalog(LAPTOP).await;
    let dated = |title, album, blob, year| {
        let mut track = new_track(title, album, blob);
        track.year = Some(year);
        track
    };
    let ids = catalog
        .register_tracks(vec![
            dated("Oldest", "Source", 1, 1990),
            dated("Remaining", "Source", 2, 2000),
            dated("Destination", "Target", 3, 2010),
        ])
        .await
        .unwrap();
    let years = || async {
        catalog
            .track_view_rows(TrackQuery::new().sort([TrackSort::AlbumYear, TrackSort::Title]))
            .await
            .unwrap()
            .into_iter()
            .map(|row| (row.title, row.year))
            .collect::<Vec<_>>()
    };
    catalog
        .set_track_field(&ids[0], TrackValue::Album("Target".to_owned()))
        .await
        .unwrap();
    assert_eq!(
        years().await,
        [
            ("Destination".to_owned(), Some(1990)),
            ("Oldest".to_owned(), Some(1990)),
            ("Remaining".to_owned(), Some(2000)),
        ]
    );
    catalog
        .clear_track_field(&ids[0], TrackField::Year)
        .await
        .unwrap();
    assert_eq!(
        years().await,
        [
            ("Remaining".to_owned(), Some(2000)),
            ("Destination".to_owned(), Some(2010)),
            ("Oldest".to_owned(), Some(2010)),
        ]
    );
    catalog.delete_track(&ids[2]).await.unwrap();
    let expected = [
        ("Oldest".to_owned(), None),
        ("Remaining".to_owned(), Some(2000)),
    ];
    assert_eq!(years().await, expected);
    catalog.rebuild().await.unwrap();
    assert_eq!(years().await, expected);
}

fn rail_ticks(step: usize) -> tape_catalog::RailSampling {
    tape_catalog::RailSampling {
        step,
        before: 0,
        after: 1,
        tail_start: i64::MAX,
    }
}

#[tokio::test]
async fn a_track_rail_ticks_are_the_rows_at_multiples_of_the_step() {
    use tape_catalog::SortValue::{Count, Seconds, Text, Year};
    use tape_core::TrackSortOrder;
    let (catalog, tag) = catalog_to_rail().await;
    let up = |sort| TrackSortOrder::new(sort, true);
    let down = |sort| TrackSortOrder::new(sort, false);
    for (filter, sort, step) in [
        (TrackFilter::All, vec![up(TrackSort::Title)], 2),
        (
            TrackFilter::All,
            vec![down(TrackSort::Year), up(TrackSort::Title)],
            3,
        ),
        (TrackFilter::All, vec![up(TrackSort::Artist)], 1),
        (TrackFilter::All, vec![up(TrackSort::AlbumYear)], 1),
        (
            TrackFilter::has_tag(tag.clone()),
            vec![down(TrackSort::Title)],
            2,
        ),
        (TrackFilter::local(), vec![up(TrackSort::Album)], 1),
        (TrackFilter::All, vec![down(TrackSort::Duration)], 3),
        (TrackFilter::All, vec![down(TrackSort::Listens)], 2),
        // A tag's order joins the tag's positions; it has no value to show.
        (
            TrackFilter::has_tag(tag.clone()),
            vec![up(TrackSort::TagOrder)],
            2,
        ),
    ] {
        let ticks = catalog
            .track_rail(&filter, &sort, rail_ticks(step))
            .await
            .unwrap();
        let rows = catalog
            .tracks(TrackQuery::new().filter(filter).sort_orders(sort.clone()))
            .await
            .unwrap();
        assert_eq!(ticks.len(), rows.len().div_ceil(step));
        for (i, tick) in ticks.iter().enumerate() {
            let row = &rows[i * step];
            assert_eq!(tick.index, i * step);
            assert_eq!(tick.id, row.id.0);
            let value = match sort[0].sort {
                TrackSort::Title => Some(Text(row.title.clone())),
                TrackSort::Artist => Some(Text(row.artist.clone())),
                TrackSort::Album => row.album.clone().map(Text),
                TrackSort::Year => row.year.map(Year),
                TrackSort::AlbumYear => catalog
                    .album(&row.album_id)
                    .await
                    .unwrap()
                    .and_then(|album| album.year)
                    .map(|year| Year(year as u32)),
                TrackSort::Duration => Some(Seconds(row.duration_seconds)),
                TrackSort::Listens => Some(Count(row.listen_count)),
                TrackSort::TagOrder => None,
                TrackSort::TrackNumber => unreachable!(),
            };
            assert_eq!(tick.label, value, "tick {i} of {sort:?}");
        }
    }
    // A key without a value gives ticks without one; an empty listing, none.
    let no_value = catalog
        .track_rail(
            &TrackFilter::All,
            &[up(TrackSort::TrackNumber)],
            rail_ticks(4),
        )
        .await
        .unwrap();
    assert_eq!(no_value.len(), 2);
    assert!(no_value.iter().all(|sample| sample.label.is_none()));
    let none = catalog
        .track_rail(&TrackFilter::has_tag(tag), &[], rail_ticks(1))
        .await
        .unwrap();
    assert_eq!(none.len(), 3);
    assert!(
        catalog
            .track_rail(&TrackFilter::has_tag(ops_tag("none")), &[], rail_ticks(1))
            .await
            .unwrap()
            .is_empty()
    );
}

#[tokio::test]
async fn rail_preloads_neighbouring_rows_and_the_end_in_listing_order() {
    let (catalog, _) = catalog_to_rail().await;
    let sort = [tape_core::TrackSortOrder::new(TrackSort::Title, false)];
    let rows = catalog
        .tracks(TrackQuery::new().sort_orders(sort.to_vec()))
        .await
        .unwrap();
    let samples = catalog
        .track_rail(
            &TrackFilter::All,
            &sort,
            tape_catalog::RailSampling {
                step: 4,
                before: 1,
                after: 2,
                tail_start: i64::try_from(rows.len() - 1).unwrap(),
            },
        )
        .await
        .unwrap();

    let indices: Vec<_> = samples.iter().map(|sample| sample.index).collect();
    let expected: Vec<_> = (0..rows.len())
        .filter(|&index| index % 4 < 2 || index % 4 == 3 || index == rows.len() - 1)
        .collect();
    assert_eq!(indices, expected);
    for sample in samples {
        assert_eq!(sample.id, rows[sample.index].id.0);
    }
}

fn ops_tag(id: &str) -> tape_core::TagId {
    tape_core::TagId(id.into())
}

#[tokio::test]
async fn album_and_artist_rail_ticks_are_the_rows_at_multiples_of_the_step() {
    use tape_catalog::SortValue::{Text, Year};
    use tape_core::{AlbumSort, AlbumSortOrder, ArtistQuery};
    let (catalog, tag) = catalog_to_rail().await;
    for filter in [
        TrackFilter::All,
        TrackFilter::has_tag(tag),
        TrackFilter::local(),
    ] {
        for sort in [
            vec![AlbumSortOrder::new(AlbumSort::Artist, true)],
            vec![AlbumSortOrder::new(AlbumSort::ArtistName, true)],
            vec![
                AlbumSortOrder::new(AlbumSort::Year, false),
                AlbumSortOrder::new(AlbumSort::Title, true),
            ],
            vec![AlbumSortOrder::new(AlbumSort::Title, true)],
        ] {
            for step in [1, 2] {
                let ticks = catalog
                    .album_rail(&filter, &sort, rail_ticks(step))
                    .await
                    .unwrap();
                let rows = catalog
                    .album_groups(AlbumGroupQuery {
                        track_filter: filter.clone(),
                        sort: sort.clone(),
                        ..AlbumGroupQuery::default()
                    })
                    .await
                    .unwrap();
                assert_eq!(ticks.len(), rows.len().div_ceil(step));
                assert_eq!(
                    rows.len(),
                    catalog.count_album_groups(&filter).await.unwrap()
                );
                for (i, tick) in ticks.iter().enumerate() {
                    let row = &rows[i * step];
                    assert_eq!(tick.index, i * step);
                    assert_eq!(tick.id, row.album_id.0);
                    let value = match sort[0].sort {
                        AlbumSort::Artist | AlbumSort::ArtistName => {
                            row.artist_name.clone().map(Text)
                        }
                        AlbumSort::Year => row.year.map(|year| Year(year as u32)),
                        AlbumSort::Title => Some(Text(row.title.clone())),
                    };
                    assert_eq!(tick.label, value, "tick {i} of {sort:?} under {filter:?}");
                }
            }
        }
        let ticks = catalog.artist_rail(&filter, rail_ticks(2)).await.unwrap();
        let rows = catalog
            .artists(ArtistQuery {
                filter: filter.clone(),
                ..ArtistQuery::default()
            })
            .await
            .unwrap();
        assert_eq!(rows.len(), catalog.count_artists(&filter).await.unwrap());
        assert_eq!(ticks.len(), rows.len().div_ceil(2));
        for (i, tick) in ticks.iter().enumerate() {
            assert_eq!(tick.index, i * 2);
            assert_eq!(tick.id, rows[i * 2].id.0);
            assert_eq!(tick.label, Some(Text(rows[i * 2].name.clone())));
        }
    }
}

#[tokio::test]
async fn explicit_sort_names_survive_renames_sync_and_rebuild_and_clear_to_automatic() {
    let a = memory_catalog(LAPTOP).await;
    let b = empty_catalog(PHONE).await;
    let mut new = new_track("Song", "Album", 99);
    new.artist = "David Bowie".into();
    new.album_artist = Some("David Bowie".into());
    new.artist_sort_name = Some("Bowie, David".into());
    new.album_artist_sort_name = Some("Bowie, David".into());
    let id = a.register_tracks(vec![new]).await.unwrap()[0].clone();
    assert_eq!(
        a.artists(Default::default()).await.unwrap()[0].sort_name,
        "bowie, david"
    );
    a.set_track_field(&id, TrackValue::Artist("The Artist".into()))
        .await
        .unwrap();
    a.set_track_field(&id, TrackValue::AlbumArtist("The Artist".into()))
        .await
        .unwrap();
    assert_eq!(
        a.artists(Default::default()).await.unwrap()[0].sort_name,
        "bowie, david"
    );
    a.clear_track_field(&id, TrackField::AlbumArtist)
        .await
        .unwrap();
    a.set_track_field(&id, TrackValue::AlbumArtist("The Artist".into()))
        .await
        .unwrap();
    assert_eq!(
        a.artists(Default::default()).await.unwrap()[0].sort_name,
        "bowie, david"
    );
    sync(&a, &b).await;
    assert_eq!(a.track(&id).await.unwrap(), b.track(&id).await.unwrap());
    b.rebuild().await.unwrap();
    assert_eq!(
        b.artists(Default::default()).await.unwrap()[0].sort_name,
        "bowie, david"
    );
    a.clear_track_field(&id, TrackField::ArtistSortName)
        .await
        .unwrap();
    a.clear_track_field(&id, TrackField::AlbumArtistSortName)
        .await
        .unwrap();
    let artists = a.artists(Default::default()).await.unwrap();
    assert_eq!(artists.len(), 1);
    assert_eq!(artists[0].sort_name, "artist");
    sync(&a, &b).await;
    assert_eq!(a.track(&id).await.unwrap(), b.track(&id).await.unwrap());
}

#[tokio::test]
async fn explicit_sort_keeps_articles_and_artist_identity_is_unique() {
    let catalog = memory_catalog(LAPTOP).await;
    let mut first = new_track("One", "Album", 97);
    first.artist = "The Artist".into();
    first.artist_sort_name = Some("The Artist".into());
    catalog.register_tracks(vec![first.clone()]).await.unwrap();
    assert_eq!(
        catalog.artists(Default::default()).await.unwrap()[0].sort_name,
        "the artist"
    );
    first.blob = BlobId([98; 32]);
    first.artist_sort_name = None;
    catalog.register_tracks(vec![first]).await.unwrap();
    let artists = catalog.artists(Default::default()).await.unwrap();
    assert_eq!(artists.len(), 1);
    assert_eq!(artists[0].sort_name, "the artist");
    assert_eq!(
        catalog.album_groups(Default::default()).await.unwrap()[0].artist_sort,
        "the artist"
    );
}

#[tokio::test]
async fn album_group_prefers_explicit_album_artist_sort() {
    let catalog = memory_catalog(LAPTOP).await;
    let mut track = new_track("One", "Album", 95);
    track.artist = "Guest".into();
    track.album_artist = Some("Ahmad Jamal".into());
    track.album_artist_sort_name = Some("Jamal, Ahmad".into());
    catalog.register_tracks(vec![track.clone()]).await.unwrap();
    track.blob = BlobId([96; 32]);
    track.album_artist_sort_name = None;
    catalog.register_tracks(vec![track]).await.unwrap();
    assert_eq!(
        catalog.album_groups(Default::default()).await.unwrap()[0].artist_sort,
        "jamal, ahmad"
    );
    let artists = catalog.artists(Default::default()).await.unwrap();
    assert_eq!(
        artists
            .iter()
            .find(|a| a.name == "Ahmad Jamal")
            .unwrap()
            .sort_name,
        "jamal, ahmad"
    );
}

#[tokio::test]
async fn reopening_recreates_the_disposable_download_cache() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("catalog.db");
    let catalog = Catalog::create(common::config(LAPTOP, &path))
        .await
        .unwrap();
    catalog
        .connection_for_tests()
        .execute("DROP TABLE downloading", ())
        .await
        .unwrap();
    drop(catalog);

    let catalog = Catalog::open(path).await.unwrap();
    catalog.set_downloading(&[]).await.unwrap();
    assert_eq!(catalog.device_id(), LAPTOP);
}

#[tokio::test]
async fn search_history_keeps_last_ten_clicked_items_newest_first_and_survives_rebuild() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("catalog.db");
    let catalog = Catalog::create(common::config(LAPTOP, &path))
        .await
        .unwrap();

    // Register 12 distinct tracks so we can test capping at 10.
    let tracks: Vec<_> = (1..=12u8)
        .map(|i| new_track(&format!("Song {i:02}"), &format!("Album {i:02}"), i))
        .collect();
    let track_ids = catalog.register_tracks(tracks).await.unwrap();
    let albums = catalog.album_groups(Default::default()).await.unwrap();
    let artists = catalog.artists(Default::default()).await.unwrap();

    let first_artist = tape_catalog::SearchItem::Artist(artists[0].id.clone());
    let first_album = tape_catalog::SearchItem::Album(albums[0].album_id.clone());

    // Record artist, album, then 10 tracks -> 12 total, oldest 2 (artist & album) dropped.
    catalog.record_search_history(&first_artist).await.unwrap();
    catalog.record_search_history(&first_album).await.unwrap();
    for track_id in &track_ids[..10] {
        catalog
            .record_search_history(&tape_catalog::SearchItem::Track(track_id.clone()))
            .await
            .unwrap();
    }

    let history = catalog.search_history().await.unwrap();
    assert_eq!(history.len(), 10);
    // Newest first: Song 10 down to Song 01.
    assert!(matches!(
        &history[0],
        tape_catalog::SearchResult::Track(t) if t.id == track_ids[9]
    ));
    assert!(matches!(
        &history[9],
        tape_catalog::SearchResult::Track(t) if t.id == track_ids[0]
    ));

    // Re-clicking an existing item promotes it to the top without creating duplicates.
    catalog
        .record_search_history(&tape_catalog::SearchItem::Track(track_ids[0].clone()))
        .await
        .unwrap();
    let history = catalog.search_history().await.unwrap();
    assert_eq!(history.len(), 10);
    assert!(matches!(
        &history[0],
        tape_catalog::SearchResult::Track(t) if t.id == track_ids[0]
    ));

    // Recording an artist and an album pushes out the two oldest tracks.
    catalog.record_search_history(&first_artist).await.unwrap();
    catalog.record_search_history(&first_album).await.unwrap();
    let history = catalog.search_history().await.unwrap();
    assert_eq!(history.len(), 10);
    assert!(matches!(
        &history[0],
        tape_catalog::SearchResult::Album(a) if a.id == albums[0].album_id
    ));
    assert!(matches!(
        &history[1],
        tape_catalog::SearchResult::Artist(a) if a.id == artists[0].id
    ));

    // Deleting Album 01's only track skips both the track and the now-gone album.
    catalog.delete_track(&track_ids[0]).await.unwrap();
    let history = catalog.search_history().await.unwrap();
    assert_eq!(history.len(), 8);
    assert!(!history.iter().any(|item| matches!(
        item,
        tape_catalog::SearchResult::Track(t) if t.id == track_ids[0]
    ) || matches!(
        item,
        tape_catalog::SearchResult::Album(a) if a.id == albums[0].album_id
    )));

    // Recording new clicks prunes dead rows so they don't eat into the 10 slots.
    catalog
        .record_search_history(&tape_catalog::SearchItem::Track(track_ids[10].clone()))
        .await
        .unwrap();
    catalog
        .record_search_history(&tape_catalog::SearchItem::Track(track_ids[11].clone()))
        .await
        .unwrap();
    let history = catalog.search_history().await.unwrap();
    assert_eq!(history.len(), 10);

    // Search history survives projection rebuild and reopen.
    catalog.rebuild().await.unwrap();
    let history = catalog.search_history().await.unwrap();
    assert_eq!(history.len(), 10);

    // Clearing removes all rows; dropping the table and reopening recreates it.
    catalog.clear_search_history().await.unwrap();
    assert!(catalog.search_history().await.unwrap().is_empty());

    catalog
        .connection_for_tests()
        .execute("DROP TABLE search_history", ())
        .await
        .unwrap();
    drop(catalog);

    let catalog = Catalog::open(path).await.unwrap();
    assert!(catalog.search_history().await.unwrap().is_empty());
}

#[tokio::test]
async fn named_album_by_artist_with_unknown_album_prefix_is_searchable() {
    let catalog = memory_catalog(LAPTOP).await;
    let mut named = new_track("Opening", "Live Sessions", 110);
    named.artist = "unknown-album:duo".into();
    let mut loose = new_track("Loose Cut", "", 111);
    loose.artist = "unknown-album:duo".into();
    loose.album = None;
    catalog.register_tracks(vec![named, loose]).await.unwrap();

    for step in ["initial", "after rebuild"] {
        let hits = catalog.search("Live Sessions", 16).await.unwrap();
        assert!(
            hits.iter().any(|hit| matches!(
                hit,
                tape_catalog::SearchResult::Album(a)
                    if a.title == "Live Sessions" && a.artist == "unknown-album:duo"
            )),
            "expected named album to be indexed ({step}), got: {hits:?}"
        );

        let duo_hits = catalog.search("duo", 16).await.unwrap();
        let albums: Vec<_> = duo_hits
            .iter()
            .filter_map(|hit| match hit {
                tape_catalog::SearchResult::Album(a) => Some(a.title.as_str()),
                _ => None,
            })
            .collect();
        assert_eq!(
            albums,
            ["Live Sessions"],
            "only the named album should be indexed ({step}), not the album-less group"
        );

        if step == "initial" {
            catalog.rebuild().await.unwrap();
        }
    }
}
