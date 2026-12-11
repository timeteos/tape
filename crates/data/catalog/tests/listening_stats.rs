mod common;
use tape_catalog::StatsBucket;
use tape_core::ops::{self, DeviceId, NewTrack};
use turso::params;

#[tokio::test]
async fn tops_group_current_metadata_and_keep_five_by_listens() {
    let catalog = common::memory_catalog(DeviceId(1)).await;
    for i in 0..7_u8 {
        let group = if i == 1 { 0 } else { i };
        let ids = catalog
            .register_tracks(vec![NewTrack {
                blob: ops::BlobId([i; 32]),
                size: 10,
                duration_seconds: 180,
                title: format!("Song {i}"),
                artist: format!("Artist {group}"),
                album: Some(format!("Album {group}")),
                album_artist: None,
                artist_sort_name: None,
                album_artist_sort_name: None,
                track_number: None,
                disc_number: None,
                year: None,
                lyrics: None,
                timed_lyrics: None,
                cover: None,
                loudness: None,
            }])
            .await
            .unwrap();
        catalog
            .record_play(&ids[0], u32::from(7 - i), 0)
            .await
            .unwrap();
    }
    // A time-only track is not a distinct track listened to and has no top entry.
    let ids = catalog
        .register_tracks(vec![NewTrack {
            blob: ops::BlobId([9; 32]),
            size: 10,
            duration_seconds: 180,
            title: "Time only".into(),
            artist: "Other".into(),
            album: None,
            album_artist: None,
            artist_sort_name: None,
            album_artist_sort_name: None,
            track_number: None,
            disc_number: None,
            year: None,
            lyrics: None,
            timed_lyrics: None,
            cover: None,
            loudness: None,
        }])
        .await
        .unwrap();
    catalog.record_play(&ids[0], 0, 50).await.unwrap();
    let stats = catalog
        .listening_stats(0, i64::MAX, 0, StatsBucket::Month)
        .await
        .unwrap();
    assert_eq!(
        (stats.tracks, stats.library_tracks, stats.listens),
        (7, 8, 28)
    );
    assert_eq!(
        (
            stats.artists.len(),
            stats.albums.len(),
            stats.top_tracks.len()
        ),
        (5, 5, 5)
    );
    assert_eq!(
        (stats.artists[0].name.as_str(), stats.artists[0].value),
        ("Artist 0", 13)
    );
    assert_eq!(
        (stats.albums[0].name.as_str(), stats.albums[0].value),
        ("Album 0", 13)
    );
    assert_eq!(
        stats.top_tracks.iter().map(|t| t.value).collect::<Vec<_>>(),
        vec![7, 6, 5, 4, 3]
    );
}

#[tokio::test]
async fn local_boundaries_tops_devices_and_deletion() {
    let catalog = common::memory_catalog(DeviceId(1)).await;
    let ids = catalog
        .register_tracks(vec![NewTrack {
            blob: ops::BlobId([1; 32]),
            size: 10,
            duration_seconds: 200,
            title: "Song".into(),
            artist: "Artist".into(),
            album: Some("Album".into()),
            album_artist: Some("Credit".into()),
            artist_sort_name: None,
            album_artist_sort_name: None,
            track_number: None,
            disc_number: None,
            year: None,
            lyrics: None,
            timed_lyrics: None,
            cover: None,
            loudness: None,
        }])
        .await
        .unwrap();
    let id = &ids[0];
    catalog
        .write(vec![ops::OperationKind::AddDevice {
            device: DeviceId(2),
            key: common::own_key(DeviceId(2)),
            name: "Phone".into(),
        }])
        .await
        .unwrap();
    // Sunday 2026-02-01 22:30 UTC becomes Monday Feb 2 00:30 at +02:00.
    // Jan 31 22:30 UTC is Feb 1 locally, testing a month boundary too.
    for (key, at, seconds, listens) in [
        ("a", 1769898600000_i64, 60, 0),
        ("b", 1769985000000, 120, 0),
        ("c", 1769985000000, 0, 3),
    ] {
        catalog.connection_for_tests().execute("INSERT INTO plays(id,track_id,device,at_ms,seconds,listens) VALUES (?1,?2,1,?3,?4,?5)",params![key,id.0.clone(),at,seconds,listens]).await.unwrap();
    }
    let stats = catalog
        .listening_stats(1769898600000, 1769985000001, 7200, StatsBucket::Day)
        .await
        .unwrap();
    assert_eq!(
        (
            stats.seconds,
            stats.listens,
            stats.tracks,
            stats.days,
            stats.library_tracks
        ),
        (180, 3, 1, 2, 1)
    );
    assert_eq!(stats.first_at_ms, Some(1769898600000));
    assert_eq!(
        stats
            .buckets
            .iter()
            .map(|b| (b.name.as_str(), b.value))
            .collect::<Vec<_>>(),
        vec![("2026-02-01", 60), ("2026-02-02", 120)]
    );
    assert_eq!(stats.hours[0], 120);
    assert_eq!(stats.hours[6 * 24], 60);
    assert_eq!(
        (&stats.artists[0].name, stats.artists[0].value),
        (&"Artist".to_owned(), 3)
    );
    assert_eq!(
        (&stats.albums[0].name, &stats.albums[0].detail),
        (&"Album".to_owned(), &"Credit".to_owned())
    );
    assert_eq!(stats.top_tracks[0].name, "Song");
    assert_eq!(stats.devices[0].name, format!("device {}", DeviceId(1)));
    assert_eq!(stats.devices[0].value, 180);
    catalog.connection_for_tests().execute("INSERT INTO plays(id,track_id,device,at_ms,seconds,listens) VALUES ('phone',?1,2,1769985000000,30,0)",params![id.0.clone()]).await.unwrap();
    let devices = catalog
        .listening_stats(0, i64::MAX, 7200, StatsBucket::Day)
        .await
        .unwrap()
        .devices;
    assert_eq!(
        devices
            .iter()
            .map(|d| (d.name.as_str(), d.value))
            .collect::<Vec<_>>(),
        vec![(stats.devices[0].name.as_str(), 180), ("Phone", 30)]
    );
    let month = catalog
        .listening_stats(0, i64::MAX, 7200, StatsBucket::Month)
        .await
        .unwrap();
    assert_eq!(
        (month.buckets[0].name.as_str(), month.buckets[0].value),
        ("2026-02", 210)
    );
    let exclusive = catalog
        .listening_stats(1769898600000, 1769985000000, 7200, StatsBucket::Day)
        .await
        .unwrap();
    assert_eq!((exclusive.seconds, exclusive.listens), (60, 0));
    catalog.delete_track(id).await.unwrap();
    let empty = catalog
        .listening_stats(0, i64::MAX, 7200, StatsBucket::Day)
        .await
        .unwrap();
    assert_eq!(
        (empty.seconds, empty.listens, empty.library_tracks),
        (0, 0, 0)
    );
    assert_eq!(empty.first_at_ms, None);
    assert!(empty.artists.is_empty());
}
