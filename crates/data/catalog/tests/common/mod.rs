#![allow(dead_code)]

use std::collections::{BTreeMap, BTreeSet};

use tape_catalog::{Catalog, CatalogConfig};
use tape_catalog_model::{AlbumView, DeviceView, Snapshot, TagView, TrackView};
use tape_core::ops::{self, DeviceId, DeviceKey};
use tape_core::{AlbumGroupQuery, ArtistQuery, TagQuery, TrackQuery};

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

/// Each track's `availability` column: true for `local`.
pub async fn availability(catalog: &Catalog) -> BTreeMap<ops::TrackId, bool> {
    let mut rows = catalog
        .connection_for_tests()
        .query("SELECT id, availability FROM tracks", ())
        .await
        .unwrap();
    let mut tracks = BTreeMap::new();
    while let Some(row) = rows.next().await.unwrap() {
        let id = ops::TrackId::try_from(&tape_core::TrackId(row.get(0).unwrap())).unwrap();
        let value: String = row.get(1).unwrap();
        assert!(matches!(value.as_str(), "local" | "remote"), "{value}");
        tracks.insert(id, value == "local");
    }
    tracks
}

/// What the catalog shows, in the reference model's terms, so the two can be
/// compared.
pub async fn snapshot(catalog: &Catalog) -> Snapshot {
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
                title: track.title,
                artist: track.artist,
                album: track.album,
                album_artist: track.album_artist,
                track_number: track.track_number,
                disc_number: track.disc_number,
                year: track.year,
                cover,
                listen_count: track.listen_count,
                listening_seconds: track.listening_seconds,
                tags,
            },
        );
    }
    let tags = catalog
        .tag_usage(TagQuery::new())
        .await
        .unwrap()
        .into_iter()
        .map(|usage| {
            (
                ops::TagId::try_from(&usage.tag.id).unwrap(),
                TagView {
                    description: usage.tag.description,
                    image: usage.tag.image,
                    name: usage.tag.name,
                    display_name: usage.tag.display_name,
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
    Snapshot {
        positions,
        tracks,
        tags,
        albums,
        artists,
        devices,
        discovery_secret,
    }
}
