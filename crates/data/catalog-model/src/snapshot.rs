use std::collections::{BTreeMap, BTreeSet};

use tape_core::ops::{
    BlobId, DeviceId, DeviceKey, DevicePlatform, DiscoverySecret, OpId, TagId, TrackArtists,
    TrackId,
};

use tape_core::{Elo, Loudness};

use crate::library::{Library, Play};

/// The replicated content of a library, as views would show it. Two devices
/// that applied the same operations must produce equal snapshots.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Snapshot {
    pub positions: BTreeMap<(TagId, TrackId), (tape_core::ops::Position, tape_core::ops::Version)>,
    pub tracks: BTreeMap<TrackId, TrackView>,
    pub tags: BTreeMap<TagId, TagView>,
    pub albums: BTreeSet<AlbumView>,
    pub artists: BTreeSet<String>,
    /// Artist pictures ever set, by artist id: the image and the banner.
    pub artist_images: BTreeMap<String, (Option<Picture>, Option<Picture>)>,
    /// Members of the library.
    pub devices: BTreeMap<DeviceId, DeviceView>,
    pub discovery_secret: Option<DiscoverySecret>,
    /// `(kind, id)` to when it was last chosen to play.
    pub play_intents: BTreeMap<(&'static str, String), u64>,
    /// Listens and listening time, by the id of the recording operation.
    pub plays: BTreeMap<OpId, Play>,
}

/// An image blob and its byte size.
pub type Picture = (BlobId, u64);

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeviceView {
    pub platform: Option<DevicePlatform>,
    pub key: DeviceKey,
    pub name: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TrackView {
    pub blob: BlobId,
    pub size: u64,
    pub duration_seconds: u32,
    pub listen_count: u64,
    pub title: String,
    pub artists: TrackArtists,
    pub album: Option<String>,
    pub album_artist: Option<String>,
    pub album_artist_sort_name: Option<String>,
    pub lyrics: Option<String>,
    pub timed_lyrics: Option<tape_core::lyrics::TimedLyrics>,
    pub track_number: Option<u32>,
    pub disc_number: Option<u32>,
    pub year: Option<u32>,
    pub cover: Option<(BlobId, u64)>,
    /// `None`: not measured. `Some(None)`: measured, nothing measurable.
    pub loudness: Option<Option<Loudness>>,
    pub elo: Option<Elo>,
    pub tags: BTreeSet<TagId>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TagView {
    pub description: Option<String>,
    pub image: (BlobId, u64),
    pub name: String,
    /// `name`, or `name - k` when `k` live tags with the same name have a
    /// lower name version.
    pub display_name: String,
}

/// Albums are not replicated: they group tracks by album title and album
/// artist (the track's first artist when there is none).
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct AlbumView {
    pub artist: String,
    pub title: String,
    /// The earliest year among its tracks.
    pub year: Option<u32>,
    pub tracks: usize,
}

// Match the catalog SQL's explicit whitespace set.
fn blank_name(name: &str) -> bool {
    name.trim_matches([' ', '\t', '\n', '\r']).is_empty()
}

pub(crate) fn build(library: &Library) -> Snapshot {
    let mut ratings = BTreeMap::new();
    for &(left, right, outcome) in library.duels.values() {
        let (a, b) = Elo::duel(
            ratings.get(&left).copied(),
            ratings.get(&right).copied(),
            outcome,
        );
        ratings.insert(left, a);
        ratings.insert(right, b);
    }
    let mut tracks: BTreeMap<TrackId, TrackView> = library
        .tracks
        .iter()
        .map(|(id, track)| {
            let view = TrackView {
                blob: track.blob,
                size: track.size,
                duration_seconds: track.duration_seconds,
                listen_count: track.listen_count,
                title: track.title.value.clone(),
                artists: track.artists.value.clone(),
                album: track.album.value.clone(),
                album_artist: track.album_artist.value.clone(),
                album_artist_sort_name: track.album_artist_sort_name.value.clone(),
                lyrics: track.lyrics.clone(),
                timed_lyrics: track.timed_lyrics.clone(),
                track_number: track.track_number.value,
                disc_number: track.disc_number.value,
                year: track.year.value,
                cover: track.cover.value,
                loudness: track.loudness.as_ref().map(|loudness| loudness.value),
                elo: ratings.get(id).copied(),
                tags: BTreeSet::new(),
            };
            (*id, view)
        })
        .collect();
    for (track, tag) in library.tag_adds.keys() {
        if let Some(view) = tracks.get_mut(track) {
            view.tags.insert(*tag);
        }
    }

    let mut by_name: BTreeMap<&str, Vec<(tape_core::ops::Version, TagId)>> = BTreeMap::new();
    for (id, tag) in &library.tags {
        by_name
            .entry(tag.name.value.as_str())
            .or_default()
            .push((tag.name.version, *id));
    }
    let mut tags = BTreeMap::new();
    for (name, mut same_name) in by_name {
        same_name.sort();
        for (rank, (_, id)) in same_name.into_iter().enumerate() {
            let display_name = if rank == 0 {
                name.to_owned()
            } else {
                format!("{name} - {rank}")
            };
            tags.insert(
                id,
                TagView {
                    description: library.tags[&id].description.value.clone(),
                    image: library.tags[&id].image.value,
                    name: name.to_owned(),
                    display_name,
                },
            );
        }
    }

    type AlbumKey = (Option<String>, Option<String>);
    let mut albums: BTreeMap<AlbumKey, (Option<u32>, usize)> = BTreeMap::new();
    let mut artists = BTreeSet::new();
    for track in tracks.values() {
        // Everyone named in the list; the unknown artist for an empty one.
        if track.artists.is_empty() {
            artists.insert("Unknown artist".to_owned());
        }
        artists.extend(track.artists.names().map(str::to_owned));
        if let Some(album_artist) = &track.album_artist {
            artists.insert(if blank_name(album_artist) {
                "Unknown artist".into()
            } else {
                album_artist.clone()
            });
        }
        let title = track.album.clone().filter(|title| !blank_name(title));
        // The album credit: the album artist, else the first artist.
        let artist = track
            .album_artist
            .clone()
            .or_else(|| track.artists.first().map(|artist| artist.name.clone()))
            .filter(|artist| !blank_name(artist));
        let entry = albums.entry((artist, title)).or_insert((None, 0));
        entry.0 = match (entry.0, track.year) {
            (Some(a), Some(b)) => Some(a.min(b)),
            (a, b) => a.or(b),
        };
        entry.1 += 1;
    }
    let albums = albums
        .into_iter()
        .map(|((artist, title), (year, tracks))| AlbumView {
            artist: artist.unwrap_or_else(|| "Unknown artist".into()),
            title: title.unwrap_or_else(|| "Unknown album".into()),
            year,
            tracks,
        })
        .collect();

    let devices = library
        .devices
        .iter()
        .map(|(id, device)| {
            let view = DeviceView {
                key: device.key,
                name: device.description.value.0.clone(),
                platform: device.description.value.1,
            };
            (*id, view)
        })
        .collect();

    let mut artist_images: BTreeMap<_, (Option<_>, Option<_>)> = BTreeMap::new();
    let pair = |cover: Option<tape_core::ops::Cover>| cover.map(|c| (c.blob, c.size));
    for (artist, image) in &library.artist_images {
        artist_images.entry(artist.clone()).or_default().0 = pair(image.value);
    }
    for (artist, banner) in &library.artist_banners {
        artist_images.entry(artist.clone()).or_default().1 = pair(banner.value);
    }

    Snapshot {
        positions: library.positions.clone(),
        tracks,
        tags,
        albums,
        artists,
        artist_images,
        devices,
        discovery_secret: library.discovery_secret.as_ref().map(|secret| secret.value),
        play_intents: library.play_intents.clone(),
        plays: library.plays.clone(),
    }
}
