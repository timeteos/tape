#![allow(dead_code)]

use std::collections::{BTreeMap, BTreeSet};

use tape_catalog::{Catalog, CatalogConfig};
use tape_catalog_model::{AlbumView, DeviceView, Play, Snapshot, TagView, TrackView};
use tape_core::ops::{self, BlobId, DeviceId, DeviceKey};
use tape_core::{AlbumGroupQuery, ArtistQuery, TagQuery, TrackQuery};

/// The image a test tag is created with.
pub fn tag_image() -> ops::Cover {
    ops::Cover {
        blob: tape_core::BlobId([66; 32]),
        size: 1,
    }
}

/// A key for a catalog's own device, unlike the keys tests add.
pub fn own_key(device: DeviceId) -> DeviceKey {
    let mut key = [device.0 as u8; 33];
    key[0] = 0x03;
    DeviceKey(key)
}

pub fn config(device: DeviceId, db_path: impl Into<std::path::PathBuf>) -> CatalogConfig {
    CatalogConfig {
        db_path: db_path.into(),
        device_id: device,
        device_key: own_key(device),
        device_name: format!("device {device}"),
        library_id: "library".into(),
        library_name: "Test library".into(),
    }
}

/// A catalog in memory: a new member, its own membership written.
pub async fn memory_catalog(device: DeviceId) -> Catalog {
    Catalog::create(config(device, ":memory:"))
        .await
        .expect("an in-memory catalog opens")
}

/// A catalog in memory with nothing in it, to replay a log into.
pub async fn empty_catalog(device: DeviceId) -> Catalog {
    Catalog::create_empty(config(device, ":memory:"))
        .await
        .expect("an in-memory catalog opens")
}

/// Each track's `on_device` column.
pub async fn on_device(catalog: &Catalog) -> BTreeMap<ops::TrackId, bool> {
    let mut rows = catalog
        .connection_for_tests()
        .query("SELECT id, on_device FROM tracks", ())
        .await
        .unwrap();
    let mut tracks = BTreeMap::new();
    while let Some(row) = rows.next().await.unwrap() {
        let id = ops::TrackId::try_from(&tape_core::TrackId(row.get(0).unwrap())).unwrap();
        let value: i64 = row.get(1).unwrap();
        assert!(matches!(value, 0 | 1), "{value}");
        tracks.insert(id, value == 1);
    }
    tracks
}

/// What the catalog shows, in the reference model's terms, so the two can be
/// compared.
pub async fn snapshot(catalog: &Catalog) -> Snapshot {
    let mut loudness = BTreeMap::new();
    let mut dueled = BTreeMap::new();
    let mut rows = catalog
        .connection_for_tests()
        .query(
            "SELECT id, loudness, loudness_v <> X'', elo_v <> X'' FROM tracks",
            (),
        )
        .await
        .unwrap();
    while let Some(row) = rows.next().await.unwrap() {
        let id = tape_core::TrackId(row.get(0).unwrap());
        let hundredths: Option<i64> = row.get(1).unwrap();
        let measured = row.get::<i64>(2).unwrap() == 1;
        let value = hundredths.map(|value| tape_core::Loudness::from_hundredths(value as i16));
        loudness.insert(id.clone(), measured.then_some(value));
        dueled.insert(id, row.get::<i64>(3).unwrap() == 1);
    }
    drop(rows);
    let mut tracks = BTreeMap::new();
    for track in catalog.tracks(TrackQuery::new()).await.unwrap() {
        let id = ops::TrackId::try_from(&track.id).unwrap();
        let cover = match (&track.cover_art, track.cover_art_size_bytes) {
            (Some(blob), Some(size)) => Some((*blob, size)),
            _ => None,
        };
        let tags: BTreeSet<ops::TagId> = catalog
            .track_tags(&track.id)
            .await
            .unwrap()
            .iter()
            .map(|tag| ops::TagId::try_from(tag).unwrap())
            .collect();
        tracks.insert(
            id,
            TrackView {
                blob: track.blob_id,
                size: track.size_bytes,
                duration_seconds: track.duration_seconds,
                listen_count: track.listen_count,
                title: track.title,
                artists: track.artists,
                album: track.album,
                album_artist: track.album_artist,
                album_artist_sort_name: track.album_artist_sort_name,
                lyrics: track.lyrics.clone(),
                timed_lyrics: track.timed_lyrics.clone(),
                track_number: track.track_number,
                disc_number: track.disc_number,
                year: track.year,
                cover,
                loudness: loudness[&track.id],
                elo: dueled[&track.id].then_some(track.elo),
                tags,
            },
        );
    }
    let tags = catalog
        .tags(TagQuery::new())
        .await
        .unwrap()
        .into_iter()
        .map(|tag| {
            (
                ops::TagId::try_from(&tag.id).unwrap(),
                TagView {
                    description: tag.description,
                    image: tag.image,
                    name: tag.name,
                    display_name: tag.display_name,
                },
            )
        })
        .collect();
    let albums = catalog
        .album_groups(AlbumGroupQuery::new())
        .await
        .unwrap()
        .into_iter()
        .map(|group| AlbumView {
            artist: group.artist_name.unwrap_or_default(),
            title: group.title,
            year: group.year.map(|year| year as u32),
            tracks: group.track_count as usize,
        })
        .collect();
    let artists = catalog
        .artists(ArtistQuery::new())
        .await
        .unwrap()
        .into_iter()
        .map(|artist| artist.name)
        .collect();
    let devices = catalog
        .devices()
        .await
        .unwrap()
        .into_iter()
        .map(|device| {
            (
                device.id,
                DeviceView {
                    platform: device.platform,
                    key: device.key,
                    name: device.name,
                },
            )
        })
        .collect();
    let discovery_secret = catalog.discovery_secret().await.unwrap();
    let mut positions = BTreeMap::new();
    let mut rows = catalog
        .connection_for_tests()
        .query(
            "SELECT tag_id, track_id, position, position_v FROM track_tag_positions",
            (),
        )
        .await
        .unwrap();
    while let Some(row) = rows.next().await.unwrap() {
        let tag = ops::TagId::try_from(&tape_core::TagId(row.get(0).unwrap())).unwrap();
        let track = ops::TrackId::try_from(&tape_core::TrackId(row.get(1).unwrap())).unwrap();
        let position = ops::Position::from_bytes(row.get(2).unwrap()).unwrap();
        let version: Vec<u8> = row.get(3).unwrap();
        let version = ops::Version {
            timestamp: ops::Timestamp(u64::from_be_bytes(version[..8].try_into().unwrap())),
            device: DeviceId(u64::from_be_bytes(version[8..].try_into().unwrap())),
        };
        positions.insert((tag, track), (position, version));
    }
    let mut plays = BTreeMap::new();
    let mut rows = catalog
        .connection_for_tests()
        .query("SELECT id, track_id, device, at_ms, seconds FROM plays", ())
        .await
        .unwrap();
    while let Some(row) = rows.next().await.unwrap() {
        let id = ops::OpId::parse_text(&row.get::<String>(0).unwrap()).unwrap();
        let play = Play {
            track: ops::TrackId::try_from(&tape_core::TrackId(row.get(1).unwrap())).unwrap(),
            device: DeviceId(row.get::<i64>(2).unwrap() as u64),
            at_ms: row.get::<i64>(3).unwrap() as u64,
            seconds: row.get::<i64>(4).unwrap() as u32,
        };
        plays.insert(id, play);
    }
    let mut artist_images = BTreeMap::new();
    let mut rows = catalog
        .connection_for_tests()
        .query(
            "SELECT artist_id, image_blob_id, image_size, banner_blob_id, banner_size FROM artist_images",
            (),
        )
        .await
        .unwrap();
    while let Some(row) = rows.next().await.unwrap() {
        let picture = |blob: usize, size: usize| {
            let blob: Option<String> = row.get(blob).unwrap();
            let size: Option<i64> = row.get(size).unwrap();
            blob.map(|blob| (BlobId::parse_text(&blob).unwrap(), size.unwrap() as u64))
        };
        artist_images.insert(row.get(0).unwrap(), (picture(1, 2), picture(3, 4)));
    }
    let mut play_intents = BTreeMap::new();
    let mut rows = catalog
        .connection_for_tests()
        .query("SELECT kind, id, last_played_ms FROM play_intents", ())
        .await
        .unwrap();
    while let Some(row) = rows.next().await.unwrap() {
        let kind: String = row.get(0).unwrap();
        let kind = ["album", "artist", "tag"]
            .into_iter()
            .find(|k| *k == kind)
            .unwrap();
        let played: i64 = row.get(2).unwrap();
        play_intents.insert((kind, row.get(1).unwrap()), played as u64);
    }
    Snapshot {
        play_intents,
        plays,
        positions,
        tracks,
        tags,
        albums,
        artists,
        artist_images,
        devices,
        discovery_secret,
    }
}
