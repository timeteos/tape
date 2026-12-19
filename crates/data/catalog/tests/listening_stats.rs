mod common;
use tape_catalog::StatsBucket;
use tape_core::ops::{self, DeviceId, NewTrack, TrackArtists};
use turso::params;

#[tokio::test]
async fn tops_group_current_metadata_and_keep_five() {
    let catalog = common::memory_catalog(DeviceId(1)).await;
    for i in 0..7_u8 {
        let group = if i == 1 { 0 } else { i };
        let ids = catalog
            .register_tracks(vec![NewTrack {
                blob: ops::BlobId([i; 32]),
                size: 10,
                duration_seconds: 180,
                title: format!("Song {i}"),
                artists: TrackArtists::one(format!("Artist {group}")),
                album: Some(format!("Album {group}")),
                album_artist: None,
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
        // The least listened track is the longest heard.
        let seconds = if i == 6 { 2000 } else { 180 };
        for _ in 0..(7 - i) {
            catalog.record_play(&ids[0], seconds).await.unwrap();
        }
    }
    // An unplayed track counts in the library total, not among listened tracks.
    catalog
        .register_tracks(vec![NewTrack {
            blob: ops::BlobId([9; 32]),
            size: 10,
            duration_seconds: 180,
            title: "Unplayed".into(),
            artists: TrackArtists::one("Other"),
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
        }])
        .await
        .unwrap();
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
    assert_eq!(
        stats
            .top_tracks_by_time
            .iter()
            .map(|t| (t.name.as_str(), t.value))
            .collect::<Vec<_>>(),
        vec![
            ("Song 6", 2000),
            ("Song 0", 1260),
            ("Song 1", 1080),
            ("Song 2", 900),
            ("Song 3", 720)
        ]
    );
}

#[tokio::test]
async fn local_boundaries_tops_devices_listens_and_deletion() {
    let catalog = common::memory_catalog(DeviceId(1)).await;
    let ids = catalog
        .register_tracks(vec![NewTrack {
            blob: ops::BlobId([1; 32]),
            size: 10,
            duration_seconds: 200,
            title: "Song".into(),
            artists: TrackArtists::one("Artist"),
            album: Some("Album".into()),
            album_artist: Some("Credit".into()),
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
    for (key, at, seconds) in [
        ("a", 1769898600000_i64, 60),
        ("b", 1769985000000, 120),
        ("c", 1769985000000, 0),
    ] {
        catalog
            .connection_for_tests()
            .execute(
                "INSERT INTO plays(id,track_id,device,at_ms,seconds) VALUES (?1,?2,1,?3,?4)",
                params![key, id.0.clone(), at, seconds],
            )
            .await
            .unwrap();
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
    assert_eq!(
        catalog.first_listen_at_ms().await.unwrap(),
        Some(1769898600000)
    );
    assert_eq!(
        stats
            .buckets
            .iter()
            .map(|b| (b.name.as_str(), b.value))
            .collect::<Vec<_>>(),
        vec![("2026-02-01", 60), ("2026-02-02", 120)]
    );
    let listens = catalog.listens(1769898600000, 1769985000001).await.unwrap();
    assert_eq!(
        listens
            .iter()
            .map(|l| (l.at_ms, l.seconds))
            .collect::<Vec<_>>(),
        vec![
            (1769898600000, 60),
            (1769985000000, 120),
            (1769985000000, 0)
        ]
    );
    assert_eq!(
        (
            listens[0].title.as_str(),
            listens[0].artists.as_str(),
            listens[0].album.as_deref(),
            listens[0].duration_seconds,
            listens[0].device.clone()
        ),
        (
            "Song",
            "Artist",
            Some("Album"),
            200,
            format!("device {}", DeviceId(1))
        )
    );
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
    catalog.connection_for_tests().execute("INSERT INTO plays(id,track_id,device,at_ms,seconds) VALUES ('phone',?1,2,1769985000000,30)",params![id.0.clone()]).await.unwrap();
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
    assert_eq!((exclusive.seconds, exclusive.listens), (60, 1));
    catalog.delete_track(id).await.unwrap();
    let empty = catalog
        .listening_stats(0, i64::MAX, 7200, StatsBucket::Day)
        .await
        .unwrap();
    assert_eq!(
        (empty.seconds, empty.listens, empty.library_tracks),
        (0, 0, 0)
    );
    assert_eq!(catalog.first_listen_at_ms().await.unwrap(), None);
    assert!(empty.artists.is_empty());
}
