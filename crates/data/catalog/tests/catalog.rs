//! The catalog's API: writing, reading, reopening, and exchanging
//! operations between two catalogs.

mod common;

use common::{empty_catalog, memory_catalog, on_device, snapshot, tag_image};
use tape_catalog::{Catalog, CatalogError, DownloadChanges};
use tape_core::ops::{
    self, Clock, DeviceId, NewTrack, OpId, Operation, OperationKind, Timestamp, TrackArtist,
    TrackArtists, TrackField, TrackValue,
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
    a.register_tracks(vec![new_track("One More Time", "Discovery", 1)])
        .await
        .unwrap();
    let artist = ArtistId("artist:Daft Punk".into());
    let renamed = ArtistId("artist:Daft Punk Duo".into());
    let avatar = BlobId([67; 32]);
    let banner = BlobId([68; 32]);

    // Before setting a default photo, the artist shows up in artists_missing_image.
    assert_eq!(a.artists_missing_image().await.unwrap().len(), 1);

    a.write(vec![OperationKind::SetArtistField {
        artist: artist.clone(),
        value: ops::ArtistValue::Image(Some(ops::Cover {
            blob: avatar,
            size: 500,
        })),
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

    // Setting the optional header photo updates banner independently without overwriting image.
    b.write(vec![OperationKind::SetArtistField {
        artist: artist.clone(),
        value: ops::ArtistValue::Banner(Some(ops::Cover {
            blob: banner,
            size: 900,
        })),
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
        a.rename_artist("Daft Punk", "Daft Punk Duo").await.unwrap(),
        1
    );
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
        OperationKind::SetArtistField {
            artist: renamed.clone(),
            value: ops::ArtistValue::Image(None),
        },
        OperationKind::SetArtistField {
            artist: renamed,
            value: ops::ArtistValue::Banner(None),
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
    use ops::TagValue;
    let a = memory_catalog(LAPTOP).await;
    let b = empty_catalog(PHONE).await;
    let tag = a.create_tag("Evening", tag_image()).await.unwrap();
    sync(&a, &b).await;
    assert_eq!(
        b.tag(&tag).await.unwrap().unwrap().image,
        (tag_image().blob, 1)
    );
    let blob = BlobId([67; 32]);
    let description = |text: &str| TagValue::Description(Some(text.into()));
    let image = TagValue::Image(ops::Cover { blob, size: 500 });
    assert!(
        a.edit_tag_field(&tag, description("Quiet music"))
            .await
            .unwrap()
    );
    assert!(b.edit_tag_field(&tag, image.clone()).await.unwrap());
    // The same value again writes nothing.
    assert!(!b.edit_tag_field(&tag, image.clone()).await.unwrap());
    sync(&a, &b).await;
    sync(&b, &a).await;
    let read = a.tag(&tag).await.unwrap().unwrap();
    assert_eq!(read.description.as_deref(), Some("Quiet music"));
    assert_eq!(read.image, (blob, 500));
    assert_eq!(a.list_tags().await.unwrap()[0], read);
    assert_eq!(a.covers().await.unwrap()[0].blob_id, blob);
    assert!(a.used_among(&[blob]).await.unwrap().contains(&blob));
    a.edit_tag_field(&tag, TagValue::Description(None))
        .await
        .unwrap();
    b.edit_tag_field(&tag, description("New")).await.unwrap();
    sync(&a, &b).await;
    sync(&b, &a).await;
    assert_eq!(a.tag(&tag).await.unwrap(), b.tag(&tag).await.unwrap());
    sync(&a, &b).await;
    a.delete_tag(&tag).await.unwrap();
    b.edit_tag_field(&tag, description("Too late"))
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
        artists: TrackArtists::one("Daft Punk"),
        album: (!album.trim().is_empty()).then(|| album.into()),
        album_artist: None,
        album_artist_sort_name: None,
        track_number: Some(u32::from(blob)),
        disc_number: None,
        year: Some(2001),
        lyrics: None,
        timed_lyrics: None,
        cover: None,
        loudness: None,
    }
}

/// The device storage of `catalog` has the audio files `blobs`: their tracks
/// are on the device, and the files reported.
async fn has(catalog: &Catalog, blobs: Vec<BlobId>) {
    catalog.record_arrivals(Vec::new(), blobs).await.unwrap();
}

/// `catalog`'s device reports having `blobs`, whether its library uses them
/// or not: the operation alone.
async fn report(catalog: &Catalog, mut blobs: Vec<BlobId>) {
    blobs.sort_unstable();
    catalog
        .write(vec![OperationKind::AcquiredFiles { blobs }])
        .await
        .unwrap();
}

/// A download of `blob` began (`true`) or ended.
async fn downloading(catalog: &Catalog, blob: BlobId, began: bool) {
    let mut changes = DownloadChanges {
        unqueued: vec![blob],
        ..DownloadChanges::default()
    };
    if began {
        changes.began.push(blob);
    } else {
        changes.ended.push(blob);
    }
    catalog.record_download_changes(&changes).await.unwrap();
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

/// `…-1` and `…-01` are one track: tagged once, and a track already tagged
/// keeps its place.
#[tokio::test]
async fn two_spellings_of_a_track_are_tagged_once() {
    let catalog = memory_catalog(LAPTOP).await;
    let tracks = catalog
        .register_tracks(vec![
            new_track("One More Time", "Discovery", 1),
            new_track("Aerodynamic", "Discovery", 2),
        ])
        .await
        .unwrap();
    let respelled = |track: &tape_core::TrackId| {
        let (device, sequence) = track.0.split_once('-').unwrap();
        tape_core::TrackId(format!("{device}-0{sequence}"))
    };
    let tag = catalog
        .create_tag("french house", tag_image())
        .await
        .unwrap();
    catalog
        .add_tag_to_tracks(&tag, &[tracks[0].clone(), respelled(&tracks[0])])
        .await
        .unwrap();
    catalog
        .add_tag_to_tracks(&tag, &[tracks[1].clone()])
        .await
        .unwrap();
    catalog
        .add_tag_to_tracks(&tag, &[respelled(&tracks[0])])
        .await
        .unwrap();
    assert_eq!(tag_order(&catalog, &tag).await, tracks);
    let (device, sequence) = tag.0.split_once('-').unwrap();
    let respelled_tag = tape_core::TagId(format!("{device}-0{sequence}"));
    catalog
        .add_tag_to_tracks(&respelled_tag, &[tracks[0].clone()])
        .await
        .unwrap();
    assert_eq!(tag_order(&catalog, &tag).await, tracks);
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

    let tag = catalog
        .create_tag("french house", tag_image())
        .await
        .unwrap();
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
    has(&catalog, vec![ops::BlobId([1; 32])]).await;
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
    phone
        .create_tag("from the phone", tag_image())
        .await
        .unwrap();

    let catalog = Catalog::create(config.clone()).await.unwrap(); // its membership
    sync(&phone, &catalog).await;
    catalog.create_tag("one", tag_image()).await.unwrap(); // Observed + tag
    drop(catalog);

    let reopened = Catalog::open(config.db_path).await.unwrap();
    assert_eq!(
        reopened.library_info().await.unwrap().library_name,
        "Test library"
    );
    let written = reopened
        .write(vec![OperationKind::RegisterTag {
            name: "two".into(),
            image: tag_image(),
        }])
        .await
        .unwrap();
    // No new Observed (nothing new was learned), and the sequence continues.
    assert_eq!(written.len(), 1);
    assert_eq!(written[0].id, OpId::new(LAPTOP, 4));
}

#[tokio::test]
async fn lyrics_survive_reopening_and_rebuilding_from_operations() {
    use tape_core::lyrics::{LyricCue, LyricTimeUnit, TimedLyrics};
    use tape_core::ops::InvalidOperation;

    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("library.db");
    let catalog = Catalog::create(common::config(LAPTOP, path.clone()))
        .await
        .unwrap();
    let mut track = new_track("Lyrics", "Album", 1);
    let lyrics = "Verse\n\nRefrain é";
    let timed = TimedLyrics {
        unit: LyricTimeUnit::MpegFrames,
        cues: vec![LyricCue {
            timestamp: 42,
            text: "Refrain é".into(),
        }],
    };
    track.lyrics = Some(lyrics.into());
    track.timed_lyrics = Some(timed.clone());

    let mut invalid = track.clone();
    invalid.lyrics = Some("invalid\0fragment".into());
    let before = catalog.operations().await.unwrap();
    assert!(matches!(
        catalog.register_tracks(vec![track.clone(), invalid]).await,
        Err(CatalogError::InvalidOperation(
            _,
            InvalidOperation::InvalidLyrics
        ))
    ));
    assert_eq!(catalog.operations().await.unwrap(), before);
    catalog.register_tracks(vec![track]).await.unwrap();
    drop(catalog);

    let catalog = Catalog::open(&path).await.unwrap();
    let before = catalog.tracks(TrackQuery::default()).await.unwrap();
    assert_eq!(before.len(), 1);
    assert_eq!(before[0].lyrics.as_deref(), Some(lyrics));
    assert_eq!(before[0].timed_lyrics.as_ref(), Some(&timed));

    catalog.rebuild().await.unwrap();
    let after = catalog.tracks(TrackQuery::default()).await.unwrap();
    assert_eq!(after[0].lyrics, before[0].lyrics);
    assert_eq!(after[0].timed_lyrics, before[0].timed_lyrics);
    drop(catalog);

    let db = turso::Builder::new_local(path.to_str().unwrap())
        .build()
        .await
        .unwrap();
    let conn = db.connect().unwrap();
    conn.execute("UPDATE tracks SET timed_lyrics = x'03'", ())
        .await
        .unwrap();
    drop(conn);
    drop(db);
    let catalog = Catalog::open(&path).await.unwrap();
    assert!(matches!(
        catalog.tracks(TrackQuery::default()).await,
        Err(CatalogError::Corrupt(message)) if message.contains("timed lyrics")
    ));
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
    let tag = laptop.create_tag("jazz", tag_image()).await.unwrap();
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
                OperationKind::SetTagField {
                    tag: tag_op,
                    value: ops::TagValue::Name("Jazz".into()),
                },
                OperationKind::RemoveTagFromTrack {
                    tag: tag_op,
                    tracks: vec![track_op],
                },
            ],
        )
        .await
        .unwrap();
    phone
        .write_at(
            Timestamp(u64::MAX / 4 + 10),
            vec![
                OperationKind::SetTagField {
                    tag: tag_op,
                    value: ops::TagValue::Name("Smooth jazz".into()),
                },
                OperationKind::AddTagToTrack {
                    tag: tag_op,
                    entries: vec![(track_op, tape_core::ops::Position::first())],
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
    laptop.create_tag("a", tag_image()).await.unwrap();
    laptop.create_tag("b", tag_image()).await.unwrap();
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
        image: tag_image(),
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
        laptop
            .create_tag(format!("t{i}"), tag_image())
            .await
            .unwrap();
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
    let ids = source
        .register_tracks(vec![
            named("Karma Police", "Radiohead", "OK Computer", 9),
            named("No Surprises", "Radiohead", "OK Computer", 10),
        ])
        .await
        .unwrap();
    source
        .decide_duel(&ids[0], &ids[1], tape_core::DuelOutcome::Left)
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
    assert_eq!(
        reopened.ranking(10).await.unwrap(),
        source.ranking(10).await.unwrap()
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
    let tag = catalog
        .create_tag(
            "favourites",
            ops::Cover {
                blob: cover,
                size: 700,
            },
        )
        .await
        .unwrap();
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
                    artists: TrackArtists::one(*artist),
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
            .map(|track| track.artists.display())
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
        .set_track_field(
            &tracks[3],
            TrackValue::Artists(TrackArtists::one("Ångström")),
        )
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
        .set_track_field(&tracks[2], TrackValue::AlbumArtist(Some("Été".into())))
        .await
        .unwrap();
    assert_eq!(
        album_artists(catalog.clone()).await,
        vec!["Ångström", "ébène", "Éclair", "Été"]
    );
    catalog
        .set_track_field(&tracks[2], TrackValue::AlbumArtist(None))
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
    let tag = a.create_tag("Evening", tag_image()).await.unwrap();
    sync(&a, &b).await;
    assert!(snapshot(&a).await.plays.is_empty());
    a.record_play(&track, 5).await.unwrap();
    a.record_play(&track, 0).await.unwrap();
    a.record_play(&gone, 120).await.unwrap();
    let plays = snapshot(&a).await.plays;
    assert_eq!(plays.len(), 3);
    let key = ops::TrackId::try_from(&track).unwrap();
    let mine: Vec<_> = plays.values().filter(|play| play.track == key).collect();
    assert_eq!(mine.len(), 2);
    assert!(mine.iter().all(|play| play.device == LAPTOP));
    assert_eq!(mine.iter().map(|play| play.seconds).sum::<u32>(), 5);
    assert_eq!(a.track(&track).await.unwrap().unwrap().listen_count, 2);
    // Deleted on one device while the other listens to it, then each applies
    // the other's operation in the opposite order.
    sync(&a, &b).await;
    b.record_play(&gone, 90).await.unwrap();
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
    let tag = catalog.create_tag("Evening", tag_image()).await.unwrap();
    let gone = catalog.create_tag("Gone", tag_image()).await.unwrap();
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
            seconds: 180,
        };
        // Each op in a batch gets a strictly increasing timestamp (+1 ms),
        // so starting `count - 1` ms earlier puts the last play at `time`.
        catalog
            .write_at(Timestamp(time - (count as u64 - 1)), vec![listen; count])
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
    phone
        .create_tag("from the phone", tag_image())
        .await
        .unwrap();
    sync(&phone, &laptop).await;

    let cover = BlobId([9; 32]);
    let mut commits = laptop.subscribe_commits();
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
    // One commit, all its operations in it.
    let commit = commits.try_recv().unwrap();
    assert!(commits.try_recv().is_err());
    let kinds: Vec<_> = commit
        .operations
        .iter()
        .map(|operation| operation.kind.clone())
        .collect();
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
    assert!(commits.try_recv().is_err(), "a failed batch published");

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

/// Whether each track of `catalog` is on its device, in the order of `tracks`.
async fn locals(catalog: &Catalog, tracks: &[tape_core::TrackId]) -> Vec<bool> {
    let all = on_device(catalog).await;
    tracks
        .iter()
        .map(|track| all[&ops::TrackId::try_from(track).unwrap()])
        .collect()
}

#[tokio::test]
async fn an_arrived_file_puts_every_track_with_the_blob_on_the_device() {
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

    has(&laptop, vec![blob(1)]).await;
    assert_eq!(locals(&laptop, &tracks).await, [true, true, false]);
    assert_eq!(laptop.file_holders(&blob(1)).await.unwrap().len(), 1);

    laptop.released_files(vec![blob(1)]).await.unwrap();
    assert_eq!(locals(&laptop, &tracks).await, [false, false, false]);
    assert!(laptop.file_holders(&blob(1)).await.unwrap().is_empty());
}

#[tokio::test]
async fn imported_tracks_arrive_with_their_files_in_one_write() {
    let laptop = memory_catalog(LAPTOP).await;
    let mut commits = laptop.subscribe_commits();
    let tracks = laptop
        .record_arrivals(
            vec![new_track("One", "Album", 1), new_track("Two", "Album", 2)],
            vec![blob(1), blob(2)],
        )
        .await
        .unwrap();
    assert_eq!(locals(&laptop, &tracks).await, [true, true]);
    let kinds: Vec<_> = commits
        .try_recv()
        .unwrap()
        .operations
        .iter()
        .filter_map(|operation| match &operation.kind {
            OperationKind::Observed { .. } => None,
            OperationKind::RegisterTrack(_) => Some("register"),
            OperationKind::AcquiredFiles { blobs } => {
                assert_eq!(blobs, &[blob(1), blob(2)]);
                Some("acquired")
            }
            _ => Some("other"),
        })
        .collect();
    assert_eq!(kinds, ["register", "register", "acquired"]);
    assert!(commits.try_recv().is_err());
}

#[tokio::test]
async fn files_are_reported_once_and_released_only_if_reported() {
    let laptop = memory_catalog(LAPTOP).await;
    let clock = laptop.clock().await.unwrap();
    has(&laptop, Vec::new()).await;
    laptop.released_files(Vec::new()).await.unwrap();
    assert_eq!(laptop.clock().await.unwrap(), clock);

    laptop
        .register_tracks(vec![
            new_track("One", "Album", 1),
            new_track("Two", "Album", 2),
        ])
        .await
        .unwrap();
    let clock = laptop.clock().await.unwrap();
    // A file no track uses is not reported.
    has(&laptop, vec![blob(9)]).await;
    assert_eq!(laptop.clock().await.unwrap(), clock);
    // Unsorted and duplicated, still one canonical operation.
    has(&laptop, vec![blob(2), blob(1), blob(2)]).await;
    assert_eq!(
        laptop.clock().await.unwrap().get(LAPTOP),
        clock.get(LAPTOP) + 1
    );
    let operations = laptop.operations().await.unwrap();
    assert_eq!(
        operations.last().unwrap().kind,
        OperationKind::AcquiredFiles {
            blobs: vec![blob(1), blob(2)]
        }
    );
    // Reported already: nothing more is written.
    has(&laptop, vec![blob(1)]).await;
    assert_eq!(
        laptop.clock().await.unwrap().get(LAPTOP),
        clock.get(LAPTOP) + 1
    );

    // A file never reported leaves without a release.
    laptop
        .register_tracks(vec![new_track("Three", "Album", 3)])
        .await
        .unwrap();
    laptop.set_on_device(&[blob(3)], true).await.unwrap();
    let clock = laptop.clock().await.unwrap();
    laptop.released_files(vec![blob(3)]).await.unwrap();
    assert_eq!(laptop.clock().await.unwrap(), clock);
    assert!(laptop.unreported_blobs().await.unwrap().is_empty());
}

#[tokio::test]
async fn the_file_of_a_deleted_track_is_released() {
    let laptop = memory_catalog(LAPTOP).await;
    let tracks = laptop
        .register_tracks(vec![new_track("One", "Album", 1)])
        .await
        .unwrap();
    has(&laptop, vec![blob(1)]).await;
    // Deleting tracks deletes their unused files after them.
    laptop.delete_tracks(&tracks).await.unwrap();
    laptop.released_files(vec![blob(1)]).await.unwrap();
    assert_eq!(
        laptop.operations().await.unwrap().last().unwrap().kind,
        OperationKind::ReleasedFiles {
            blobs: vec![blob(1)]
        }
    );
    assert!(laptop.file_holders(&blob(1)).await.unwrap().is_empty());
}

#[tokio::test]
async fn a_rebuild_keeps_a_released_file_off_the_device() {
    let laptop = memory_catalog(LAPTOP).await;
    let first = laptop
        .register_tracks(vec![new_track("One", "Album", 1)])
        .await
        .unwrap();
    has(&laptop, vec![blob(1)]).await;
    laptop.delete_tracks(&first).await.unwrap();
    // Registered while the file was reported: replayed, it starts on the
    // device; the release after it does not say otherwise.
    let second = laptop
        .register_tracks(vec![new_track("One again", "Album", 1)])
        .await
        .unwrap();
    laptop.released_files(vec![blob(1)]).await.unwrap();
    assert_eq!(locals(&laptop, &second).await, [false]);
    laptop.rebuild().await.unwrap();
    assert_eq!(locals(&laptop, &second).await, [false]);
}

/// A blob per index, in increasing order.
fn numbered_blob(index: u32) -> BlobId {
    let mut bytes = [0; 32];
    bytes[..4].copy_from_slice(&index.to_be_bytes());
    BlobId(bytes)
}

#[tokio::test]
async fn long_file_lists_are_split_into_operations_of_at_most_the_cap() {
    let cap = ops::MAX_FILES_PER_OPERATION;
    let count = 2 * cap + 1;
    let laptop = memory_catalog(LAPTOP).await;
    let tracks = laptop
        .register_tracks(
            (0..count as u32)
                .map(|index| NewTrack {
                    blob: numbered_blob(index),
                    title: format!("Track {index}"),
                    ..new_track("", "Album", 0)
                })
                .collect(),
        )
        .await
        .unwrap();
    let blobs: Vec<BlobId> = (0..count as u32).map(numbered_blob).collect();
    let lists = |operations: Vec<ops::Operation>| -> Vec<usize> {
        operations
            .into_iter()
            .filter_map(|operation| match operation.kind {
                OperationKind::AcquiredFiles { blobs } | OperationKind::ReleasedFiles { blobs } => {
                    Some(blobs.len())
                }
                _ => None,
            })
            .collect()
    };

    has(&laptop, blobs.clone()).await;
    assert_eq!(lists(laptop.operations().await.unwrap()), [cap, cap, 1]);
    assert!(locals(&laptop, &tracks).await.iter().all(|local| *local));

    laptop.released_files(blobs).await.unwrap();
    assert_eq!(
        lists(laptop.operations().await.unwrap()),
        [cap, cap, 1, cap, cap, 1]
    );
    assert!(locals(&laptop, &tracks).await.iter().all(|local| !local));
}

#[tokio::test]
async fn a_list_padded_to_its_shape_changes_only_its_own_blobs() {
    // Three blobs are bound as four values, the last one twice.
    let laptop = memory_catalog(LAPTOP).await;
    let tracks = laptop
        .register_tracks(vec![
            new_track("One", "Album", 1),
            new_track("Two", "Album", 2),
            new_track("Three", "Album", 3),
            new_track("Four", "Album", 4),
        ])
        .await
        .unwrap();
    has(&laptop, vec![blob(1), blob(2), blob(3)]).await;
    assert_eq!(locals(&laptop, &tracks).await, [true, true, true, false]);
    let mut rows = 0;
    for n in 1..=4 {
        rows += laptop.file_holders(&blob(n)).await.unwrap().len();
    }
    assert_eq!(rows, 3);

    laptop
        .released_files(vec![blob(1), blob(2), blob(3)])
        .await
        .unwrap();
    assert_eq!(locals(&laptop, &tracks).await, [false, false, false, false]);
    assert!(laptop.file_holders(&blob(3)).await.unwrap().is_empty());
}

#[tokio::test]
async fn a_received_release_removes_the_holder_without_touching_on_device() {
    let laptop = memory_catalog(LAPTOP).await;
    let phone = memory_catalog(PHONE).await;
    let tracks = laptop
        .register_tracks(vec![credited(
            "One",
            "Album",
            1,
            &[("Daft Punk", None), ("Guest", None)],
        )])
        .await
        .unwrap();
    has(&laptop, vec![blob(1)]).await;
    sync(&laptop, &phone).await;
    has(&phone, vec![blob(1)]).await;
    sync(&phone, &laptop).await;
    assert_eq!(laptop.file_holders(&blob(1)).await.unwrap().len(), 2);

    let tag = laptop
        .create_tag(
            "mix",
            ops::Cover {
                blob: blob(9),
                size: 20,
            },
        )
        .await
        .unwrap();
    laptop.add_tag_to_tracks(&tag, &tracks).await.unwrap();
    assert_eq!(laptop.reported_tags(PHONE).await.unwrap()[&tag], 1);

    let album = laptop.track(&tracks[0]).await.unwrap().unwrap().album_id;
    let reports = laptop
        .reported_availability(
            PHONE,
            &[blob(1)],
            std::slice::from_ref(&album),
            &[
                ArtistId("artist:Daft Punk".into()),
                ArtistId("artist:Guest".into()),
            ],
            None,
        )
        .await
        .unwrap();
    assert_eq!(reports.blobs, [blob(1)].into_iter().collect());
    assert_eq!(reports.albums[&album], 1);
    assert_eq!(reports.artists[&ArtistId("artist:Daft Punk".into())], 1);
    assert_eq!(reports.artists[&ArtistId("artist:Guest".into())], 1);

    // A scroll retains overlaps and drops everything outside the new window.
    let next = laptop
        .reported_availability(PHONE, &[blob(1), blob(2)], &[], &[], Some(&reports))
        .await
        .unwrap();
    assert_eq!(next.blobs, reports.blobs);
    assert!(next.albums.is_empty() && next.artists.is_empty());
    let last = laptop
        .reported_availability(PHONE, &[blob(2)], &[], &[], Some(&next))
        .await
        .unwrap();
    assert!(last.blobs.is_empty());

    phone.released_files(vec![blob(1)]).await.unwrap();
    sync(&phone, &laptop).await;
    let reports = laptop
        .reported_availability(
            PHONE,
            &[blob(1)],
            std::slice::from_ref(&album),
            &[
                ArtistId("artist:Daft Punk".into()),
                ArtistId("artist:Guest".into()),
            ],
            None,
        )
        .await
        .unwrap();
    assert!(reports.blobs.is_empty());
    assert!(laptop.reported_tags(PHONE).await.unwrap().is_empty());
    assert_eq!(reports.albums[&album], 0);
    assert!(reports.artists.values().all(|n| *n == 0));
    let holders = laptop.file_holders(&blob(1)).await.unwrap();
    assert_eq!(holders.len(), 1);
    assert_eq!(holders[0].id, LAPTOP);
    // The laptop still has the file itself.
    assert_eq!(locals(&laptop, &tracks).await, [true]);
    assert_eq!(locals(&phone, &tracks).await, [false]);
}

#[tokio::test]
async fn another_devices_report_does_not_change_on_device() {
    let laptop = memory_catalog(LAPTOP).await;
    let phone = memory_catalog(PHONE).await;
    let tracks = laptop
        .register_tracks(vec![new_track("One", "Album", 1)])
        .await
        .unwrap();
    sync(&laptop, &phone).await;
    has(&phone, vec![blob(1)]).await;
    sync(&phone, &laptop).await;

    assert_eq!(locals(&laptop, &tracks).await, [false]);
    assert_eq!(locals(&phone, &tracks).await, [true]);
    let holders = laptop.file_holders(&blob(1)).await.unwrap();
    assert_eq!(holders.len(), 1);
    assert_eq!(holders[0].id, PHONE);
}

#[tokio::test]
async fn a_track_received_for_a_file_reported_here_starts_on_the_device() {
    // The laptop has the file, for a track of its own, when the phone's
    // track with the same file arrives.
    let laptop = memory_catalog(LAPTOP).await;
    let phone = memory_catalog(PHONE).await;
    laptop
        .register_tracks(vec![new_track("Mine", "Album", 1)])
        .await
        .unwrap();
    has(&laptop, vec![blob(1)]).await;
    let tracks = phone
        .register_tracks(vec![new_track("One", "Album", 1)])
        .await
        .unwrap();
    sync(&phone, &laptop).await;
    assert_eq!(locals(&laptop, &tracks).await, [true]);

    // The track arrives before the file.
    let laptop = memory_catalog(LAPTOP).await;
    let phone = memory_catalog(PHONE).await;
    let tracks = phone
        .register_tracks(vec![new_track("One", "Album", 1)])
        .await
        .unwrap();
    sync(&phone, &laptop).await;
    assert_eq!(locals(&laptop, &tracks).await, [false]);
    has(&laptop, vec![blob(1)]).await;
    assert_eq!(locals(&laptop, &tracks).await, [true]);
    // A report alone, without the device storage, changes nothing here.
    let other = phone
        .register_tracks(vec![new_track("Two", "Album", 2)])
        .await
        .unwrap();
    sync(&phone, &laptop).await;
    report(&laptop, vec![blob(2)]).await;
    assert_eq!(locals(&laptop, &other).await, [false]);
}

#[tokio::test]
async fn a_new_track_of_a_file_starts_as_the_other_tracks_of_the_file() {
    let laptop = memory_catalog(LAPTOP).await;
    let phone = memory_catalog(PHONE).await;
    laptop
        .register_tracks(vec![
            new_track("Here", "Album", 1),
            new_track("Not here", "Album", 2),
        ])
        .await
        .unwrap();
    // On the device, not reported yet; reported, but gone since.
    laptop.set_on_device(&[blob(1)], true).await.unwrap();
    has(&laptop, vec![blob(2)]).await;
    laptop.set_on_device(&[blob(2)], false).await.unwrap();
    let tracks = phone
        .register_tracks(vec![
            new_track("Same as here", "Other", 1),
            new_track("Same as not here", "Other", 2),
        ])
        .await
        .unwrap();
    sync(&phone, &laptop).await;
    assert_eq!(locals(&laptop, &tracks).await, [true, false]);
}

#[tokio::test]
async fn unreported_blobs_are_those_on_the_device_once_each() {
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
    assert!(laptop.unreported_blobs().await.unwrap().is_empty());

    assert!(
        laptop
            .set_on_device(&[blob(1), blob(2), blob(3)], true)
            .await
            .unwrap()
    );
    assert!(!laptop.set_on_device(&[blob(1)], true).await.unwrap());
    assert_eq!(
        laptop.unreported_blobs().await.unwrap(),
        vec![blob(1), blob(2), blob(3)]
    );

    has(&laptop, vec![blob(2)]).await;
    assert_eq!(
        laptop.unreported_blobs().await.unwrap(),
        vec![blob(1), blob(3)]
    );
}

#[tokio::test]
async fn reconciling_sets_on_device_from_the_device_storage() {
    let laptop = memory_catalog(LAPTOP).await;
    let tracks = laptop
        .register_tracks(vec![
            new_track("One", "Album", 1),
            new_track("Same file", "Other", 1),
            new_track("Two", "Album", 2),
            new_track("Three", "Album", 3),
        ])
        .await
        .unwrap();
    has(&laptop, vec![blob(1), blob(2)]).await;
    let clock = laptop.clock().await.unwrap();
    // The storage has "One" and "Three" (and a file no track uses), not "Two".
    assert!(
        laptop
            .reconcile_on_device(&[blob(1), blob(3), blob(9)])
            .await
            .unwrap()
    );
    assert_eq!(locals(&laptop, &tracks).await, [true, true, false, true]);
    // Nothing is written to the log: telling the others is the app's.
    assert_eq!(laptop.clock().await.unwrap(), clock);
    assert!(
        !laptop
            .reconcile_on_device(&[blob(1), blob(3)])
            .await
            .unwrap()
    );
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
    let tag = laptop.create_tag("Keep", tag_image()).await.unwrap();
    laptop.add_tag_to_tracks(&tag, &tracks[..1]).await.unwrap();
    laptop
        .record_arrivals(Vec::new(), vec![blob(1), blob(2), blob(3)])
        .await
        .unwrap();
    report(&phone, vec![blob(3), blob(4)]).await;
    sync(&phone, &laptop).await;
    let album = laptop.track(&tracks[1]).await.unwrap().unwrap().album_id;
    let scope = TrackFilter::album(album);
    assert_eq!(
        laptop.removal_counts(&scope, None, None).await.unwrap(),
        RemovalCounts {
            scope_tracks: 5,
            local_tracks: 4,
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
            local_tracks: 4,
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
            local_tracks: 4,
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
    has(&laptop, vec![blob(1), blob(4)]).await;
    // A blob no track uses counts for nothing.
    laptop.set_downloading(&[blob(2), blob(9)]).await.unwrap();
    let tag = laptop.create_tag("Mix", tag_image()).await.unwrap();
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
    downloading(&laptop, blob(2), false).await;
    downloading(&laptop, blob(3), true).await;
    // Asked twice: no harm.
    downloading(&laptop, blob(3), true).await;
    let in_album = TrackFilter::album(album.clone());
    assert_eq!(
        laptop.collection_files(&in_album).await.unwrap(),
        files(3, 1, 1)
    );
    // What is neither here nor coming: "Two".
    assert_eq!(laptop.to_download(&in_album).await.unwrap(), (1, 4_000));
    // Marking it pending counts it as pending and excludes it from `to_download`.
    laptop
        .record_download_changes(&DownloadChanges {
            queued: vec![blob(2)],
            ..DownloadChanges::default()
        })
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
        .record_download_changes(&DownloadChanges {
            unqueued: vec![blob(2)],
            ..DownloadChanges::default()
        })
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
    report(&phone, vec![blob(4)]).await;
    sync(&phone, &laptop).await;
    let holders = laptop
        .file_holders_among(&[blob(1), blob(4)])
        .await
        .unwrap();
    assert_eq!(holders[&blob(1)].len(), 1);
    assert_eq!(holders[&blob(1)][0].id, LAPTOP);
    assert_eq!(holders[&blob(4)].len(), 2);
    assert!(holders[&blob(4)].iter().any(|device| device.id == PHONE));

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
    downloading(&laptop, blob(2), true).await;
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

    report(&laptop, vec![blob(1)]).await;
    report(&phone, vec![blob(1), blob(2)]).await;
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

    laptop
        .write(vec![OperationKind::ReleasedFiles {
            blobs: vec![blob(1)],
        }])
        .await
        .unwrap();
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
    has(&laptop, vec![blob(1)]).await;
    phone
        .describe_device(PHONE, "My phone", ops::DevicePlatform::Android)
        .await
        .unwrap();
    report(&phone, vec![blob(1), blob(2)]).await;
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
    downloading(&laptop, blob(2), true).await;
    assert!(sources(in_album.clone()).await.is_empty());
    downloading(&laptop, blob(2), false).await;
    // A removed member is no source.
    laptop.remove_device(PHONE).await.unwrap();
    assert!(sources(in_album).await.is_empty());
}

#[tokio::test]
async fn file_holders_among_lists_each_blob_once_in_one_order() {
    let laptop = memory_catalog(LAPTOP).await;
    let phone = memory_catalog(PHONE).await;
    report(&laptop, vec![blob(1)]).await;
    report(&phone, vec![blob(1), blob(2)]).await;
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
    gamma.artists = TrackArtists::one("Guest");
    gamma.album_artist = Some("Various".into());
    let mut delta = new_track("Delta", "Far", 4);
    delta.artists = TrackArtists::one("Remote Only");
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
    let tag = catalog.create_tag("favourites", tag_image()).await.unwrap();
    catalog.add_tag_to_tracks(&tag, &tracks[..2]).await.unwrap();
    has(&catalog, vec![blob(1), blob(3)]).await;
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
    catalog.released_files(vec![blob(1)]).await.unwrap();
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
    gamma.artists = TrackArtists::one("Guest");
    let mut delta = new_track("Delta", "Far", 4);
    delta.artists = TrackArtists::one("Remote Only");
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
        artists: TrackArtists::one(artist),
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
            artists: TrackArtists::one("Guest Singer"),
            album_artist: Some("Orchestra Baobab".into()),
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
            artists: TrackArtists::one("Lonely Artist"),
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
                value: TrackValue::AlbumArtist(Some("Various Artists".into())),
            },
            OperationKind::SetTrackField {
                track: id,
                value: TrackValue::Album(Some("Compilation of Aliens".into())),
            },
        ])
        .await
        .unwrap();
    let edited = catalog.track(&track.id).await.unwrap().unwrap();
    assert_eq!(edited.artist_ids(), [ArtistId("artist:Radiohead".into())]);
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
        .set_track_field(&track.id, TrackValue::AlbumArtist(None))
        .await
        .unwrap();
    catalog
        .set_track_field(&track.id, TrackValue::Album(None))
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
    first.artists = TrackArtists::one("Alpha");
    first.album_artist = Some("Credit".into());
    let mut second = new_track("One tag, local", "Two", 42);
    second.artists = TrackArtists::one("Alpha");
    let mut third = new_track("Other artist", "Three", 43);
    third.artists = TrackArtists::one("Beta");
    let tracks = catalog
        .register_tracks(vec![first, second, third])
        .await
        .unwrap();
    catalog
        .released_files(vec![blob(41), blob(42), blob(43)])
        .await
        .unwrap();
    has(&catalog, vec![blob(42), blob(43)]).await;
    let a = catalog.create_tag("a", tag_image()).await.unwrap();
    let b = catalog.create_tag("b", tag_image()).await.unwrap();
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
    has(&catalog, vec![blob(41)]).await;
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
            before: TrackValue::Album(Some("Old".into())),
            after: TrackValue::Album(Some("New".into())),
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
        before: TrackValue::Album(Some("Old".into())),
        after: TrackValue::Album(Some("Draft".into())),
    };
    catalog
        .set_track_field(&ids[0], TrackValue::Album(Some("Peer edit".into())))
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
        before: TrackValue::Album(Some("Old".into())),
        after: TrackValue::Album(Some("New".into())),
    };
    let title = TrackEdit {
        track: id.clone(),
        field: TrackField::Title,
        before: TrackValue::Title("A".into()),
        after: TrackValue::Title("x".repeat(ops::MAX_TEXT_BYTES + 1)),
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
    let tag = catalog.create_tag("playlist", tag_image()).await.unwrap();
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
    let tag = catalog.create_tag("playlist", tag_image()).await.unwrap();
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
    let tag = a.create_tag("playlist", tag_image()).await.unwrap();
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
    let tag = a.create_tag("playlist", tag_image()).await.unwrap();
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
    missing.artists = TrackArtists::default();
    let mut blank = new_track("Blank album track", "   ", 202);
    blank.artists = TrackArtists::default();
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
    assert!(raw[0].artists.is_empty());
    let tag = catalog.create_tag("selected", tag_image()).await.unwrap();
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
async fn tracks_without_artists_share_one_browsing_identity() {
    use tape_core::ArtistQuery;
    let catalog = memory_catalog(LAPTOP).await;
    let mut tracks = Vec::new();
    for index in 0..3 {
        let mut track = new_track("Missing artist", "", 220 + index as u8);
        track.artists = TrackArtists::default();
        track.album = None;
        track.album_artist = None;
        tracks.push(track);
    }
    let mut named = new_track("Real named artist", "", 223);
    named.artists = TrackArtists::one("Unknown artist");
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
    let tag = catalog
        .create_tag("one variant", tag_image())
        .await
        .unwrap();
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
    assert!(
        catalog
            .track(&ids[2])
            .await
            .unwrap()
            .unwrap()
            .artists
            .is_empty()
    );
    for id in &ids[..3] {
        catalog
            .set_track_field(id, TrackValue::Album(Some("Named album".into())))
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
    for (index, album) in [None, None, Some("Named album"), Some("Named album")]
        .into_iter()
        .enumerate()
    {
        let mut track = new_track(&format!("Artwork track {index}"), "", 230 + index as u8);
        track.album = album.map(str::to_owned);
        track.artists = TrackArtists::default();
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
            before: TrackValue::Album(Some("Named album".into())),
            after: TrackValue::Album(None),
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
    track.artists = TrackArtists::default();
    track.album = None;
    track.album_artist = None;
    let id = catalog
        .register_tracks(vec![track])
        .await
        .unwrap()
        .remove(0);
    let initial = catalog.track(&id).await.unwrap().unwrap();
    assert!(initial.artists.is_empty());
    assert_eq!(initial.album, None);
    assert_eq!(initial.artist_ids(), [ArtistId("unknown-artist".into())]);
    assert_eq!(
        initial.album_id.0,
        "unknown-album:756E6B6E6F776E2D617274697374"
    );
    let stored = |catalog: Catalog, id: tape_core::TrackId| async move {
        let mut rows = catalog
            .connection_for_tests()
            .query(
                "SELECT artist_id_1, album_id, album_artist_id FROM tracks WHERE id = ?1",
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
        ("unknown-artist".into(), initial.album_id.0, None)
    );
    catalog
        .set_track_field(&id, TrackValue::Artists(TrackArtists::one("Named")))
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
        .set_track_field(&id, TrackValue::Album(Some("Record".into())))
        .await
        .unwrap();
    assert_eq!(
        catalog.track(&id).await.unwrap().unwrap().album_id.0,
        "Named\0Record"
    );
    catalog
        .set_track_field(&id, TrackValue::Artists(TrackArtists::default()))
        .await
        .unwrap();
    assert_eq!(
        catalog.track(&id).await.unwrap().unwrap().album_id.0,
        "unknown-artist-album:5265636F7264"
    );
    catalog
        .set_track_field(&id, TrackValue::Album(None))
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
    let tag = catalog.create_tag("all", tag_image()).await.unwrap();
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
    let current = tape_catalog::schema::CATALOG_SCHEMA_VERSION;
    for unsupported in [33, 34, current + 1].map(|version| version.to_string()) {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("catalog.db");
        let catalog = Catalog::create(common::config(LAPTOP, &path))
            .await
            .unwrap();
        catalog
            .connection_for_tests()
            .execute(
                "UPDATE schema_meta SET value = ?1 WHERE key = 'catalog_schema_version'",
                [unsupported.as_str()],
            )
            .await
            .unwrap();
        drop(catalog);
        match Catalog::open(&path).await {
            Err(CatalogError::Schema(message)) => {
                assert!(
                    message.contains(&format!("expected {current}")),
                    "got: {message}"
                );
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
async fn tag_names_longer_than_64_characters_are_refused() {
    let catalog = memory_catalog(LAPTOP).await;
    catalog
        .create_tag("é".repeat(64), tag_image())
        .await
        .unwrap();
    assert!(
        catalog
            .create_tag("é".repeat(65), tag_image())
            .await
            .is_err()
    );
    // The table refuses it too, whatever writes it.
    let insert = |name: String| {
        format!(
            "INSERT INTO tags (id, name, name_v, display_name, description_v, image_blob_id, image_size, image_v, last_used) \
             VALUES ('{}', '{name}', x'', '{name}', x'', 'b', 1, x'', 0)",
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
        for artists in [TrackArtists::one("Named"), TrackArtists::default()]
            .into_iter()
            .cycle()
            .take(30)
        {
            writer
                .set_track_field(&written, TrackValue::Artists(artists))
                .await
                .unwrap();
        }
    });
    for _ in 0..40 {
        let track = catalog.track(&id).await.unwrap().unwrap();
        let (artist, album) = if track.artists.is_empty() {
            (
                "unknown-artist".to_owned(),
                "unknown-artist-album:5265636F7264".to_owned(),
            )
        } else {
            let name = &track.artists.first().unwrap().name;
            (format!("artist:{name}"), format!("{name}\0Record"))
        };
        assert_eq!(track.artist_ids(), [ArtistId(artist)]);
        assert_eq!(track.album_id.0, album);
    }
    task.await.unwrap();
}

#[tokio::test]
async fn names_sort_without_their_article_and_the_the_is_ordinary() {
    let catalog = memory_catalog(LAPTOP).await;
    let by = |artist: &str, title: &str, blob: u8| NewTrack {
        artists: TrackArtists::one(artist),
        album_artist: Some(artist.into()),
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
    let artists_of_tracks: Vec<String> = tracks.iter().map(|t| t.artists.display()).collect();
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
        track.artists = TrackArtists::one(artist);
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
    has(&catalog, vec![blob(1), blob(4)]).await;
    let tag = catalog.create_tag("Evening", tag_image()).await.unwrap();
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
        .set_track_field(&ids[0], TrackValue::Album(Some("Target".to_owned())))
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
        .set_track_field(&ids[0], TrackValue::Year(None))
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
    use tape_catalog::SortValue::{Bytes, Count, Seconds, Text, Year};
    use tape_core::TrackSortOrder;
    let (catalog, tag) = catalog_to_rail().await;
    let ids = catalog.track_ids(TrackQuery::new()).await.unwrap();
    catalog
        .decide_duel(&ids[0], &ids[1], tape_core::DuelOutcome::Left)
        .await
        .unwrap();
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
        // The tracks that never dueled come last, without a value.
        (TrackFilter::All, vec![down(TrackSort::Elo)], 1),
        (TrackFilter::All, vec![up(TrackSort::Size)], 2),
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
                // The album credit: the album artist, else the first artist.
                TrackSort::Artist => Some(Text(
                    row.album_artist
                        .clone()
                        .or_else(|| row.artists.first().map(|artist| artist.name.clone()))
                        .unwrap_or_else(|| "Unknown artist".into()),
                )),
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
                TrackSort::Elo => row.elo.map(|elo| Count(elo.rating.into())),
                TrackSort::Size => Some(Bytes(row.size_bytes)),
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
    let bowie = |name: &str| {
        TrackArtists::new(vec![TrackArtist {
            name: name.into(),
            sort_name: Some("Bowie, David".into()),
        }])
        .unwrap()
    };
    new.artists = bowie("David Bowie");
    new.album_artist = Some("David Bowie".into());
    new.album_artist_sort_name = Some("Bowie, David".into());
    let id = a.register_tracks(vec![new]).await.unwrap()[0].clone();
    assert_eq!(
        a.artists(Default::default()).await.unwrap()[0].sort_name,
        "bowie, david"
    );
    a.set_track_field(&id, TrackValue::Artists(bowie("The Artist")))
        .await
        .unwrap();
    a.set_track_field(&id, TrackValue::AlbumArtist(Some("The Artist".into())))
        .await
        .unwrap();
    assert_eq!(
        a.artists(Default::default()).await.unwrap()[0].sort_name,
        "bowie, david"
    );
    a.set_track_field(&id, TrackValue::AlbumArtist(None))
        .await
        .unwrap();
    a.set_track_field(&id, TrackValue::AlbumArtist(Some("The Artist".into())))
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
    a.set_track_field(&id, TrackValue::Artists(TrackArtists::one("The Artist")))
        .await
        .unwrap();
    a.set_track_field(&id, TrackValue::AlbumArtistSortName(None))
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
    first.artists = TrackArtists::new(vec![TrackArtist {
        name: "The Artist".into(),
        sort_name: Some("The Artist".into()),
    }])
    .unwrap();
    catalog.register_tracks(vec![first.clone()]).await.unwrap();
    assert_eq!(
        catalog.artists(Default::default()).await.unwrap()[0].sort_name,
        "the artist"
    );
    first.blob = BlobId([98; 32]);
    first.artists = TrackArtists::one("The Artist");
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
    track.artists = TrackArtists::one("Guest");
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
    named.artists = TrackArtists::one("unknown-album:duo");
    let mut loose = new_track("Loose Cut", "", 111);
    loose.artists = TrackArtists::one("unknown-album:duo");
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

#[tokio::test]
async fn a_track_registered_with_its_loudness_is_measured_by_its_registration() {
    let catalog = memory_catalog(LAPTOP).await;
    let lufs = tape_core::Loudness::from_lufs;
    let mut commits = catalog.subscribe_commits();
    let ids = catalog
        .register_tracks(vec![
            NewTrack {
                loudness: lufs(-12.0),
                ..new_track("Tagged", "Album", 1)
            },
            new_track("Untagged", "Other", 2),
        ])
        .await
        .unwrap();
    let commit = commits.try_recv().unwrap();
    assert!(
        commit
            .operations
            .iter()
            .all(|operation| !operation.kind.is_loudness())
    );
    assert!(commits.try_recv().is_err());
    assert_eq!(
        catalog.playback_loudness(&ids[0]).await.unwrap(),
        lufs(-12.0)
    );
    has(&catalog, vec![ops::BlobId([1; 32]), ops::BlobId([2; 32])]).await;
    assert_eq!(
        catalog.tracks_to_measure(None, 10).await.unwrap(),
        [(ids[1].clone(), ops::BlobId([2; 32]))]
    );
}

#[tokio::test]
async fn playback_loudness_is_the_albums_or_the_tracks_own() {
    let catalog = memory_catalog(LAPTOP).await;
    let lufs = tape_core::Loudness::from_lufs;
    let ids = catalog
        .register_tracks(vec![
            new_track("Loud", "Album", 1),
            new_track("Loud too", "Album", 2),
            new_track("Unmeasured", "Album", 3),
            new_track("Nothing", "Unmeasured album", 4),
            // Loose tracks of one artist, grouped but not an album; one
            // without a duration.
            NewTrack {
                album: None,
                duration_seconds: 0,
                ..new_track("Single", "unused", 5)
            },
            NewTrack {
                album: None,
                ..new_track("Other single", "unused", 6)
            },
        ])
        .await
        .unwrap();
    catalog
        .set_loudness(vec![
            (ids[0].clone(), lufs(-10.0)),
            (ids[1].clone(), lufs(-20.0)),
            (ids[3].clone(), None),
            (ids[4].clone(), lufs(-14.0)),
            (ids[5].clone(), lufs(-30.0)),
        ])
        .await
        .unwrap();
    let loudness = |index: usize| {
        let catalog = &catalog;
        let id = ids[index].clone();
        async move { catalog.playback_loudness(&id).await.unwrap() }
    };

    // The power average of equal durations at -10 and -20 LUFS:
    // 10·log10((10^-1 + 10^-2) / 2), for every track of the album.
    assert_eq!(loudness(0).await, lufs(-12.596));
    assert_eq!(loudness(2).await, lufs(-12.596));
    assert_eq!(loudness(3).await, None);
    // Each loose track its own, without a duration too.
    assert_eq!(loudness(4).await, lufs(-14.0));
    assert_eq!(loudness(5).await, lufs(-30.0));

    // Only the tracks whose file this device has, and that nobody measured,
    // are left to measure ("measured, no loudness" counts as measured).
    has(
        &catalog,
        vec![
            ops::BlobId([3; 32]),
            ops::BlobId([4; 32]),
            ops::BlobId([5; 32]),
        ],
    )
    .await;
    assert_eq!(catalog.count_tracks_to_measure().await.unwrap(), 1);
    let to_measure = catalog.tracks_to_measure(None, 10).await.unwrap();
    assert_eq!(to_measure, [(ids[2].clone(), ops::BlobId([3; 32]))]);
    assert!(
        catalog
            .tracks_to_measure(Some(&ids[2]), 10)
            .await
            .unwrap()
            .is_empty()
    );
}

#[tokio::test]
async fn concurrent_loudness_measures_converge_and_never_overwrite_a_measure() {
    let laptop = memory_catalog(LAPTOP).await;
    let phone = memory_catalog(PHONE).await;
    let ids = laptop
        .register_tracks(vec![
            new_track("Song", "Album", 1),
            new_track("Gone", "Album", 2),
        ])
        .await
        .unwrap();
    sync(&laptop, &phone).await;
    let lufs = tape_core::Loudness::from_lufs;

    // Each measures it before knowing of the other: one value, one "none".
    laptop
        .set_loudness(vec![(ids[0].clone(), lufs(-10.0))])
        .await
        .unwrap();
    phone
        .set_loudness(vec![(ids[0].clone(), None)])
        .await
        .unwrap();
    sync(&laptop, &phone).await;
    sync(&phone, &laptop).await;
    async fn stored(catalog: &Catalog) -> Vec<(Option<i64>, Vec<u8>)> {
        let mut rows = catalog
            .connection_for_tests()
            .query("SELECT loudness, loudness_v FROM tracks ORDER BY id", ())
            .await
            .unwrap();
        let mut all = Vec::new();
        while let Some(row) = rows.next().await.unwrap() {
            all.push((
                row.get::<Option<i64>>(0).unwrap(),
                row.get::<Vec<u8>>(1).unwrap(),
            ));
        }
        all
    }
    assert_eq!(stored(&laptop).await, stored(&phone).await);

    // A measured track is not measured again, a deleted one is skipped.
    let before = laptop.clock().await.unwrap();
    laptop
        .set_loudness(vec![(ids[0].clone(), lufs(-30.0))])
        .await
        .unwrap();
    assert_eq!(laptop.clock().await.unwrap(), before);
    laptop.delete_tracks(&ids[1..]).await.unwrap();
    laptop
        .set_loudness(vec![
            (ids[1].clone(), lufs(-12.0)),
            (ids[0].clone(), lufs(-30.0)),
        ])
        .await
        .unwrap();
}

#[tokio::test]
async fn finding_tracks_to_measure_uses_the_partial_index() {
    let catalog = memory_catalog(LAPTOP).await;
    for sql in [
        "SELECT COUNT(*) FROM tracks WHERE on_device = 1 AND loudness_v = X''",
        "SELECT id, blob_id FROM tracks WHERE id > '' AND on_device = 1 \
         AND loudness_v = X'' ORDER BY id LIMIT 64",
    ] {
        let mut rows = catalog
            .connection_for_tests()
            .query(&format!("EXPLAIN QUERY PLAN {sql}"), ())
            .await
            .unwrap();
        let mut plan = String::new();
        while let Some(row) = rows.next().await.unwrap() {
            plan.push_str(&format!("{:?}\n", row.get_value(3)));
        }
        eprintln!("{sql}\n{plan}");
        assert!(plan.contains("idx_tracks_unmeasured"), "{sql}\n{plan}");
    }
}

#[tokio::test]
async fn empty_values_beat_older_sets_in_lww_projection() {
    use ops::{ArtistValue, Cover, TagValue};
    use tape_core::Loudness;

    let a = memory_catalog(LAPTOP).await;
    let b = empty_catalog(PHONE).await;
    let mut track_data = new_track("Song", "Initial", 10);
    track_data.artists = TrackArtists::one("Artist");
    let track_id = a.register_tracks(vec![track_data]).await.unwrap().remove(0);
    let tag_id = a.create_tag("Chill", tag_image()).await.unwrap();
    sync(&a, &b).await;

    let track_op = ops::TrackId::try_from(&track_id).unwrap();
    let tag_op = ops::TagId::try_from(&tag_id).unwrap();
    let artist_id = ArtistId("artist:Artist".into());
    let cover = Cover {
        blob: BlobId([77; 32]),
        size: 123,
    };

    // Older set on device B at T=1_000_000_000_000, newer empty value on device A at T+10.
    let older = Timestamp(u64::MAX / 4);
    let newer = Timestamp(u64::MAX / 4 + 10);
    b.write_at(
        older,
        vec![
            OperationKind::SetTrackField {
                track: track_op,
                value: TrackValue::Album(Some("Older album".into())),
            },
            OperationKind::SetTrackField {
                track: track_op,
                value: TrackValue::Loudness(Some(Loudness::from_hundredths(-1400))),
            },
            OperationKind::SetTagField {
                tag: tag_op,
                value: TagValue::Description(Some("Older desc".into())),
            },
            OperationKind::SetArtistField {
                artist: artist_id.clone(),
                value: ArtistValue::Image(Some(cover)),
            },
        ],
    )
    .await
    .unwrap();
    a.write_at(
        newer,
        vec![
            OperationKind::SetTrackField {
                track: track_op,
                value: TrackValue::Album(None),
            },
            OperationKind::SetTrackField {
                track: track_op,
                value: TrackValue::Loudness(None),
            },
            OperationKind::SetTagField {
                tag: tag_op,
                value: TagValue::Description(None),
            },
            OperationKind::SetArtistField {
                artist: artist_id.clone(),
                value: ArtistValue::Image(None),
            },
        ],
    )
    .await
    .unwrap();

    // Deliver older operations to A (after A's empty values), and newer empty values to B.
    sync(&b, &a).await;
    sync(&a, &b).await;

    for catalog in [&a, &b] {
        let track = catalog.track(&track_id).await.unwrap().unwrap();
        assert_eq!(track.album, None);
        assert_eq!(track.loudness, None);
        // Empty loudness still marks the track as measured (loudness_v != X'').
        catalog
            .set_on_device(&[BlobId([10; 32])], true)
            .await
            .unwrap();
        assert!(
            catalog
                .tracks_to_measure(None, 10)
                .await
                .unwrap()
                .is_empty()
        );
        assert_eq!(
            catalog.tag(&tag_id).await.unwrap().unwrap().description,
            None
        );
        assert!(
            catalog
                .artist_images_by_ids(std::slice::from_ref(&artist_id))
                .await
                .unwrap()
                .is_empty()
        );
    }
    assert_eq!(snapshot(&a).await, snapshot(&b).await);
}

#[tokio::test]
async fn bulk_track_and_tag_mutations_chunk_into_list_operations() {
    let a = memory_catalog(LAPTOP).await;
    let b = empty_catalog(PHONE).await;
    let count = ops::MAX_TAG_ADDS_PER_OPERATION + 5;
    let new_tracks: Vec<_> = (0..count)
        .map(|i| new_track(&format!("Track {i:02}"), "Bulk", i as u8))
        .collect();
    let ids = a.register_tracks(new_tracks).await.unwrap();
    let tag = a.create_tag("BulkTag", tag_image()).await.unwrap();

    // Add 34 tracks: 2 AddTagToTrack operations (29 + 5), preserving tag order.
    let ops_before = a.operations().await.unwrap().len();
    a.add_tag_to_tracks(&tag, &ids).await.unwrap();
    let ops_after_add = a.operations().await.unwrap();
    let add_ops: Vec<_> = ops_after_add[ops_before..]
        .iter()
        .filter(|op| matches!(op.kind, OperationKind::AddTagToTrack { .. }))
        .collect();
    assert_eq!(add_ops.len(), 2);
    let ordered = a
        .track_ids(
            TrackQuery::new()
                .filter(TrackFilter::has_tag(tag.clone()))
                .sort([TrackSort::TagOrder]),
        )
        .await
        .unwrap();
    assert_eq!(ordered, ids);

    // Remove all 34 tracks from tag: 1 RemoveTagFromTrack operation.
    let ops_before = a.operations().await.unwrap().len();
    a.remove_tag_from_tracks(&tag, &ids).await.unwrap();
    let ops_after_remove = a.operations().await.unwrap();
    let remove_ops: Vec<_> = ops_after_remove[ops_before..]
        .iter()
        .filter(|op| matches!(op.kind, OperationKind::RemoveTagFromTrack { .. }))
        .collect();
    assert_eq!(remove_ops.len(), 1);
    assert!(
        a.track_ids(TrackQuery::new().filter(TrackFilter::has_tag(tag.clone())))
            .await
            .unwrap()
            .is_empty()
    );

    // Delete all 34 tracks: 1 DeleteTrack operation.
    let ops_before = a.operations().await.unwrap().len();
    a.delete_tracks(&ids).await.unwrap();
    let ops_after_delete = a.operations().await.unwrap();
    let delete_ops: Vec<_> = ops_after_delete[ops_before..]
        .iter()
        .filter(|op| matches!(op.kind, OperationKind::DeleteTrack { .. }))
        .collect();
    assert_eq!(delete_ops.len(), 1);
    assert!(a.tracks(TrackQuery::new()).await.unwrap().is_empty());

    // Replicating the log to B and rebuilding A both converge to empty.
    sync(&a, &b).await;
    assert_eq!(snapshot(&a).await, snapshot(&b).await);
    a.rebuild().await.unwrap();
    assert_eq!(snapshot(&a).await, snapshot(&b).await);
}

// The artists of a track (ADR 0017).

fn credited(title: &str, album: &str, blob: u8, artists: &[(&str, Option<&str>)]) -> NewTrack {
    NewTrack {
        artists: TrackArtists::new(
            artists
                .iter()
                .map(|(name, sort_name)| TrackArtist {
                    name: (*name).into(),
                    sort_name: sort_name.map(Into::into),
                })
                .collect(),
        )
        .unwrap(),
        ..new_track(title, album, blob)
    }
}

async fn all_artist_names(catalog: &Catalog) -> Vec<String> {
    let mut names: Vec<String> = catalog
        .artists(tape_core::ArtistQuery::new())
        .await
        .unwrap()
        .into_iter()
        .map(|artist| artist.name)
        .collect();
    names.sort();
    names
}

#[tokio::test]
async fn the_slots_hold_the_list_and_the_artists_view_never_joins_it() {
    let catalog = memory_catalog(LAPTOP).await;
    let ids = catalog
        .register_tracks(vec![credited(
            "Archangel",
            "Untrue",
            1,
            &[
                ("Burial", None),
                ("Four Tet", Some("Tet, Four")),
                ("Thom Yorke", None),
            ],
        )])
        .await
        .unwrap();
    let mut rows = catalog
        .connection_for_tests()
        .query(
            "SELECT artist_1, artist_id_1, artist_sort_name_1, artist_sort_1,
                    artist_2, artist_id_2, artist_sort_name_2, artist_sort_2,
                    artist_3, artist_id_3, artist_4, artist_id_4, artist_sort_4, credit_sort
             FROM tracks",
            (),
        )
        .await
        .unwrap();
    let row = rows.next().await.unwrap().unwrap();
    let text = |index| row.get::<Option<String>>(index).unwrap();
    let some = |s: &str| Some(s.to_string());
    assert_eq!(
        [text(0), text(1), text(2), text(3)],
        [some("Burial"), some("artist:Burial"), None, some("burial")]
    );
    assert_eq!(
        [text(4), text(5), text(6), text(7)],
        [
            some("Four Tet"),
            some("artist:Four Tet"),
            some("Tet, Four"),
            some("tet, four")
        ]
    );
    assert_eq!(
        [text(8), text(9)],
        [some("Thom Yorke"), some("artist:Thom Yorke")]
    );
    assert_eq!([text(10), text(11), text(12)], [None, None, None]);
    assert_eq!(text(13), some("burial"));
    drop(rows);

    assert_eq!(
        all_artist_names(&catalog).await,
        ["Burial", "Four Tet", "Thom Yorke"]
    );
    let track = catalog.track(&ids[0]).await.unwrap().unwrap();
    assert_eq!(track.artists.display(), "Burial, Four Tet & Thom Yorke");
}

#[tokio::test]
async fn a_track_is_found_and_counted_under_each_of_its_artists() {
    let catalog = memory_catalog(LAPTOP).await;
    catalog
        .register_tracks(vec![
            credited("One", "A", 1, &[("X", None), ("Y", None), ("Z", None)]),
            credited("Two", "B", 2, &[("Y", None)]),
        ])
        .await
        .unwrap();
    let by = |name: &str| TrackFilter::artist(ArtistId(format!("artist:{name}")));
    assert_eq!(titles(&catalog, by("Z")).await, ["One"]);
    let mut y = titles(&catalog, by("Y")).await;
    y.sort();
    assert_eq!(y, ["One", "Two"]);
    let files = catalog
        .artist_files(&["X", "Y", "Z"].map(|n| ArtistId(format!("artist:{n}"))))
        .await
        .unwrap();
    let count = |n: &str| files[&ArtistId(format!("artist:{n}"))].tracks;
    assert_eq!([count("X"), count("Y"), count("Z")], [1, 2, 1]);
}

#[tokio::test]
async fn an_artist_or_album_artist_filter_finds_the_credits_of_a_name() {
    let catalog = memory_catalog(LAPTOP).await;
    catalog
        .register_tracks(vec![
            credited("One", "A", 1, &[("X", None), ("Y", None)]),
            NewTrack {
                album_artist: Some("Y".into()),
                ..credited("Two", "B", 2, &[("W", None)])
            },
            credited("Three", "C", 3, &[("W", None)]),
        ])
        .await
        .unwrap();
    let y = ArtistId("artist:Y".into());
    let filter = TrackFilter::Or(vec![
        TrackFilter::artist(y.clone()),
        TrackFilter::AlbumArtists(vec![y]),
    ]);
    let mut found = titles(&catalog, filter).await;
    found.sort();
    assert_eq!(found, ["One", "Two"]);
    assert!(
        titles(&catalog, TrackFilter::AlbumArtists(Vec::new()))
            .await
            .is_empty()
    );
}

#[tokio::test]
async fn an_album_credit_filter_matches_own_albums_and_excludes_featurings() {
    let catalog = memory_catalog(LAPTOP).await;
    catalog
        .register_tracks(vec![
            // Own album via first artist (no explicit album_artist).
            credited("Solo", "A", 1, &[("Y", None), ("Z", None)]),
            // Own album via explicit album_artist even when Y is second in the track's list.
            NewTrack {
                album_artist: Some("Y".into()),
                ..credited("OwnAlbumCollab", "B", 2, &[("X", None), ("Y", None)])
            },
            // Guest feature on X's album (no album_artist, X is first artist).
            credited("GuestFeature", "C", 3, &[("X", None), ("Y", None)]),
            // Compilation where Y is the sole track artist, but album_artist is Various Artists.
            NewTrack {
                album_artist: Some("Various Artists".into()),
                ..credited("Compilation", "D", 4, &[("Y", None)])
            },
            // Interlude on Y's album that does not name Y in the track's artist list.
            NewTrack {
                album_artist: Some("Y".into()),
                ..credited("OtherArtistOnYAlbum", "E", 5, &[("W", None)])
            },
        ])
        .await
        .unwrap();
    let y = ArtistId("artist:Y".into());
    let own = TrackFilter::and(vec![
        TrackFilter::artist(y.clone()),
        TrackFilter::album_credit(y),
    ]);
    let mut found = titles(&catalog, own).await;
    found.sort();
    assert_eq!(found, ["OwnAlbumCollab", "Solo"]);
    assert!(
        titles(&catalog, TrackFilter::AlbumCredits(Vec::new()))
            .await
            .is_empty()
    );
}

#[tokio::test]
async fn renaming_the_second_artist_keeps_the_others_and_merges_into_existing_names() {
    let catalog = memory_catalog(LAPTOP).await;
    let ids = catalog
        .register_tracks(vec![
            credited(
                "One",
                "A",
                1,
                &[("X", None), ("Y", Some("Why")), ("Z", None)],
            ),
            credited("Two", "B", 2, &[("W", None)]),
        ])
        .await
        .unwrap();
    assert_eq!(catalog.rename_artist("Y", "Y2").await.unwrap(), 1);
    let track = catalog.track(&ids[0]).await.unwrap().unwrap();
    assert_eq!(track.artists.names().collect::<Vec<_>>(), ["X", "Y2", "Z"]);
    assert_eq!(
        track.artists.as_slice()[1].sort_name.as_deref(),
        Some("Why")
    );
    assert_eq!(all_artist_names(&catalog).await, ["W", "X", "Y2", "Z"]);

    // Merging into a name the list already has drops the duplicate.
    assert_eq!(catalog.rename_artist("Y2", "Z").await.unwrap(), 1);
    let track = catalog.track(&ids[0]).await.unwrap().unwrap();
    assert_eq!(track.artists.names().collect::<Vec<_>>(), ["X", "Z"]);
}

#[tokio::test]
async fn an_album_belongs_to_its_album_artist_else_to_its_first_artist() {
    let catalog = memory_catalog(LAPTOP).await;
    let ids = catalog
        .register_tracks(vec![
            credited("One", "Album", 1, &[("First", None), ("Second", None)]),
            NewTrack {
                album_artist: Some("Various".into()),
                ..credited("Two", "Album", 2, &[("Third", None)])
            },
        ])
        .await
        .unwrap();
    let one = catalog.track(&ids[0]).await.unwrap().unwrap();
    let two = catalog.track(&ids[1]).await.unwrap().unwrap();
    assert_eq!(one.album_id.0, "First\0Album");
    assert_eq!(two.album_id.0, "Various\0Album");
}

#[tokio::test]
async fn a_duel_rates_both_tracks_and_ranks_them() {
    let catalog = memory_catalog(LAPTOP).await;
    let ids = catalog
        .register_tracks(vec![
            new_track("First", "Album", 1),
            new_track("Second", "Album", 2),
            new_track("Third", "Album", 3),
        ])
        .await
        .unwrap();
    assert_eq!(catalog.ranking(10).await.unwrap(), Default::default());
    let mut commits = catalog.subscribe_commits();
    catalog
        .decide_duel(&ids[0], &ids[1], tape_core::DuelOutcome::Right)
        .await
        .unwrap();
    let commit = commits.try_recv().unwrap();
    assert!(commit.operations.iter().all(|op| op.kind.is_duel()));
    assert_eq!(commit.operations.len(), 1);
    // The second duel starts from what the first gave.
    catalog
        .decide_duel(&ids[2], &ids[1], tape_core::DuelOutcome::Draw)
        .await
        .unwrap();

    let ranking = catalog.ranking(10).await.unwrap();
    let rated: Vec<_> = ranking
        .tracks
        .iter()
        .map(|track| (track.title.as_str(), track.elo))
        .collect();
    let (_, second) = tape_core::Elo::duel(None, None, tape_core::DuelOutcome::Right);
    let (third, second) = tape_core::Elo::duel(None, Some(second), tape_core::DuelOutcome::Draw);
    let elo = |rating, duels| Some(tape_core::Elo { rating, duels });
    assert_eq!(
        rated,
        [
            ("Second", Some(second)),
            ("Third", Some(third)),
            ("First", elo(1480, 1)),
        ]
    );
    assert_eq!((ranking.rated, ranking.duels), (3, 2));
    assert_eq!(catalog.ranking(1).await.unwrap().tracks.len(), 1);
    let mut history = tape_catalog::DuelHistory::default();
    let decisions = catalog.read_duels(&mut history).await.unwrap();
    assert_eq!(
        decisions,
        [
            (
                ids[0].clone(),
                ids[1].clone(),
                tape_core::DuelOutcome::Right
            ),
            (ids[2].clone(), ids[1].clone(), tape_core::DuelOutcome::Draw),
        ]
    );
    assert!(catalog.read_duels(&mut history).await.unwrap().is_empty());

    // Each sync page delivers a complete decision.
    let peer = empty_catalog(PHONE).await;
    let mut ops = catalog.operations().await.unwrap();
    let last = ops.pop().unwrap();
    peer.append(ops).await.unwrap();
    let mut cursor = tape_catalog::DuelHistory::default();
    assert_eq!(peer.read_duels(&mut cursor).await.unwrap(), decisions[..1]);
    peer.append(vec![last]).await.unwrap();
    assert_eq!(peer.read_duels(&mut cursor).await.unwrap(), decisions[1..]);
    let candidates = catalog.duel_candidates(false).await.unwrap();
    assert_eq!(candidates.len(), 3);
    // On this device only: the tracks whose file is here.
    assert!(catalog.duel_candidates(true).await.unwrap().is_empty());
    let here = catalog.track(&ids[2]).await.unwrap().unwrap().blob_id;
    catalog.set_on_device(&[here], true).await.unwrap();
    assert_eq!(
        catalog.duel_candidates(true).await.unwrap(),
        [ids[2].clone()]
    );

    // A track that was deleted duels no more; nothing is written.
    catalog.delete_track(&ids[0]).await.unwrap();
    while commits.try_recv().is_ok() {}
    catalog
        .decide_duel(&ids[0], &ids[1], tape_core::DuelOutcome::Left)
        .await
        .unwrap();
    assert!(commits.try_recv().is_err());
    assert!(
        catalog
            .decide_duel(&ids[1], &ids[1], tape_core::DuelOutcome::Left)
            .await
            .is_err()
    );
    // The duel's pair as `rated_tracks` reads it, in the order asked.
    let pair = catalog
        .rated_tracks(&[ids[2].clone(), ids[1].clone()])
        .await
        .unwrap();
    assert_eq!(
        pair.iter()
            .map(|track| track.title.as_str())
            .collect::<Vec<_>>(),
        ["Third", "Second"]
    );
    assert_eq!(catalog.ranking(10).await.unwrap().duels, 2);
}

#[tokio::test]
async fn concurrent_duels_converge_even_after_deletion_and_rebuild() {
    use tape_core::{DuelOutcome, Elo};
    let laptop = memory_catalog(LAPTOP).await;
    // The high bit reverses the order if compared as signed SQLite integers.
    let phone = empty_catalog(DeviceId(1 << 63)).await;
    let ids = laptop
        .register_tracks(vec![
            new_track("Left", "Album", 1),
            new_track("Right", "Album", 2),
        ])
        .await
        .unwrap();
    phone
        .append(laptop.operations().await.unwrap())
        .await
        .unwrap();
    let decision = |outcome| OperationKind::RecordDuel {
        left: ops::TrackId::try_from(&ids[0]).unwrap(),
        right: ops::TrackId::try_from(&ids[1]).unwrap(),
        outcome,
    };
    let wall = Timestamp(
        laptop
            .operations()
            .await
            .unwrap()
            .last()
            .unwrap()
            .timestamp
            .0
            + 100,
    );
    // The phone first emits Observed. Tie both decisions on timestamp so
    // the laptop's lower device ID orders its decision first on both peers.
    let a = laptop
        .write_at(Timestamp(wall.0 + 1), vec![decision(DuelOutcome::Left)])
        .await
        .unwrap();
    let b = phone
        .write_at(wall, vec![decision(DuelOutcome::Right)])
        .await
        .unwrap();
    assert_eq!(a.last().unwrap().timestamp, b.last().unwrap().timestamp);
    laptop.delete_track(&ids[0]).await.unwrap();
    laptop.append(b.clone()).await.unwrap();
    assert_eq!(laptop.append(b).await.unwrap(), 0);
    phone
        .append(laptop.operations().await.unwrap())
        .await
        .unwrap();
    let (left, right) = Elo::duel(None, None, DuelOutcome::Left);
    let (_, expected) = Elo::duel(Some(left), Some(right), DuelOutcome::Right);
    for catalog in [&phone, &laptop] {
        let ranking = catalog.ranking(10).await.unwrap();
        assert_eq!((ranking.rated, ranking.duels), (1, 2));
        assert_eq!(ranking.tracks[0].elo, Some(expected));
        catalog.rebuild().await.unwrap();
        assert_eq!(catalog.ranking(10).await.unwrap(), ranking);
    }
}

#[tokio::test]
async fn bulk_fill_defers_remote_and_local_duels_until_finalization() {
    use tape_core::DuelOutcome;
    let source = memory_catalog(LAPTOP).await;
    let ids = source
        .register_tracks(vec![
            new_track("Left", "Album", 1),
            new_track("Right", "Album", 2),
        ])
        .await
        .unwrap();
    source
        .decide_duel(&ids[0], &ids[1], DuelOutcome::Left)
        .await
        .unwrap();
    let client = empty_catalog(PHONE).await;
    client
        .fill_bulk(async {
            let mut page = source.operations().await.unwrap();
            let decision = page.pop().unwrap();
            client.append(page).await.unwrap();
            client.append(vec![decision]).await.unwrap();
            client
                .decide_duel(&ids[0], &ids[1], DuelOutcome::Draw)
                .await
                .unwrap();
            assert!(
                client
                    .rated_tracks(&ids)
                    .await
                    .unwrap()
                    .iter()
                    .all(|track| track.elo.is_none())
            );
        })
        .await
        .unwrap();
    source
        .decide_duel(&ids[0], &ids[1], DuelOutcome::Draw)
        .await
        .unwrap();
    let scores = |r: tape_catalog::Ranking| {
        r.tracks
            .into_iter()
            .map(|track| (track.id, track.elo))
            .collect::<Vec<_>>()
    };
    assert_eq!(
        scores(client.ranking(10).await.unwrap()),
        scores(source.ranking(10).await.unwrap())
    );
}

#[tokio::test]
async fn a_remote_self_duel_is_rejected_before_it_enters_the_log() {
    let catalog = memory_catalog(LAPTOP).await;
    let ids = catalog
        .register_tracks(vec![new_track("Only", "Album", 1)])
        .await
        .unwrap();
    let track = ops::TrackId::try_from(&ids[0]).unwrap();
    let invalid = Operation {
        id: OpId::new(PHONE, 1),
        timestamp: Timestamp(100),
        kind: OperationKind::RecordDuel {
            left: track,
            right: track,
            outcome: tape_core::DuelOutcome::Draw,
        },
    };
    assert!(matches!(
        catalog.append(vec![invalid]).await,
        Err(CatalogError::InvalidOperation(
            _,
            ops::InvalidOperation::SelfDuel
        ))
    ));
    assert_eq!(catalog.clock().await.unwrap().get(PHONE), 0);
    assert_eq!(catalog.ranking(10).await.unwrap().duels, 0);
}
