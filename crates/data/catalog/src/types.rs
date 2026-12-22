use std::path::PathBuf;

use tape_core::ops::{DeviceId, DeviceKey, DevicePlatform, TrackArtists, UNKNOWN_ARTIST};
use tape_core::{AlbumId, ArtistId, ArtistLink, BlobId, TagId, TrackId};

/// The pages of the artists of a track, in order; the unknown artist's for an
/// empty list.
pub fn artist_links(artists: &TrackArtists) -> Vec<ArtistLink> {
    if artists.is_empty() {
        return vec![ArtistLink {
            id: ArtistId(crate::grouping::UNKNOWN_ARTIST_ID.to_owned()),
            name: UNKNOWN_ARTIST.to_owned(),
        }];
    }
    artists
        .names()
        .map(|name| ArtistLink {
            id: ArtistId(crate::grouping::artist_id(name)),
            name: name.to_owned(),
        })
        .collect()
}

/// What a new catalog is created with ([`crate::Catalog::create`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CatalogConfig {
    pub db_path: PathBuf,
    /// This device's id in the library, drawn for this membership; kept by
    /// the catalog from then on.
    pub device_id: DeviceId,
    /// This device's key and name: the catalog's first operation adds its
    /// membership with them.
    pub device_key: DeviceKey,
    pub device_name: String,
    pub library_id: String,
    pub library_name: String,
}

/// An artist's explicit artwork blobs: the default photo (lists + fallback)
/// and an optional larger header photo for the artist view.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ArtistImages {
    pub image: Option<BlobId>,
    pub banner: Option<BlobId>,
}

impl ArtistImages {
    /// Image for the artist view: the optional header photo, falling back to the default photo.
    pub fn detail(&self) -> Option<BlobId> {
        self.banner.or(self.image)
    }

    pub fn is_empty(&self) -> bool {
        self.image.is_none() && self.banner.is_none()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LibraryInfo {
    pub library_id: String,
    pub library_name: String,
    pub created_at_ms: i64,
}

/// The value of a listing's first sort key at one row: a tick of its rail
/// (ADR 0012).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SortValue {
    Text(String),
    Year(u32),
    Seconds(u32),
    Count(u64),
    Bytes(u64),
}

/// A member of the library: a device that may sync it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Device {
    pub platform: Option<DevicePlatform>,
    pub id: DeviceId,
    pub key: DeviceKey,
    pub name: String,
}

/// Every replicated field of a track, plus its local ids and tags.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Track {
    pub id: TrackId,
    pub blob_id: BlobId,
    pub size_bytes: u64,
    pub duration_seconds: u32,
    pub title: String,
    /// Its artists, with their explicit sort names (ADR 0017).
    pub artists: TrackArtists,
    /// The stored browsing group, including an unknown album when metadata is missing.
    pub album_id: AlbumId,
    pub album: Option<String>,
    pub album_artist: Option<String>,
    pub album_artist_sort_name: Option<String>,
    pub lyrics: Option<String>,
    pub timed_lyrics: Option<tape_core::lyrics::TimedLyrics>,
    pub track_number: Option<u32>,
    pub disc_number: Option<u32>,
    pub year: Option<u32>,
    pub cover_art: Option<BlobId>,
    pub cover_art_size_bytes: Option<u64>,
    /// Number of recorded listens for the track.
    pub listen_count: u64,
    /// Its loudness, from its tags or measured; `None` if neither gave one
    /// (ADR 0007).
    pub loudness: Option<tape_core::Loudness>,
    /// Its Elo rating; `None` if it never dueled.
    pub elo: Option<tape_core::Elo>,
}

/// A track a search found, with its own cover (if it has one).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FoundTrack {
    pub id: TrackId,
    pub title: String,
    /// Shown as [`TrackArtists::display`].
    pub artists: TrackArtists,
    pub album_id: AlbumId,
    pub album: Option<String>,
    pub duration_seconds: u32,
    pub cover_art: Option<BlobId>,
    /// Its audio file.
    pub blob_id: BlobId,
}

/// An album a search found: its artist is the album artist, or the artist
/// when there is none; its cover is the album's cover.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FoundAlbum {
    pub id: AlbumId,
    pub title: String,
    pub artist: String,
    pub year: Option<u32>,
    pub cover_art: Option<BlobId>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FoundArtist {
    pub id: ArtistId,
    pub name: String,
}

/// One artist, album or track as identified in search hits and search history.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SearchItem {
    Artist(ArtistId),
    Album(AlbumId),
    Track(TrackId),
}

/// One hit of a text search ([`crate::Catalog::search`]), ranked best first.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SearchResult {
    Artist(FoundArtist),
    Album(FoundAlbum),
    Track(FoundTrack),
}

/// A track as a list row shows it. Whether this device has its files is
/// the device storage's to say.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CatalogTrackRow {
    pub track_id: TrackId,
    pub blob_id: Option<BlobId>,
    pub blob_size_bytes: Option<u64>,
    pub title: String,
    /// The album credit's id: the album artist, else the first artist.
    pub artist_id: Option<ArtistId>,
    /// The album credit: the album artist, else the first artist.
    pub artist_name: String,
    /// The pages of all its artists.
    pub artists: Vec<ArtistLink>,
    pub album_id: AlbumId,
    pub album_title: String,
    pub artwork_blob_id: Option<BlobId>,
    pub artwork_size_bytes: Option<u64>,
    pub duration_seconds: u32,
    pub listen_count: u64,
    /// `None` until its first duel.
    pub elo: Option<tape_core::Elo>,
    pub track_number: Option<u32>,
    pub disc_number: Option<u32>,
    /// The year shown in the listing, selected by its sort.
    pub year: Option<u32>,
}

/// The audio files of a collection (an album, an artist, a tag, the
/// library), as this device has them. Counted per track: a file two tracks
/// share counts twice.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct CollectionFiles {
    pub tracks: u32,
    /// Tracks whose file this device has (`on_device`).
    pub local: u32,
    /// Tracks whose file is being downloaded (the `downloading` table).
    pub downloading: u32,
    /// Tracks whose download was requested and is queued (not started yet).
    pub pending: u32,
    pub bytes: u64,
    pub local_bytes: u64,
}

/// What changed in this device's downloads, written together (ADR 0005).
/// A blob is in one list of each pair at most.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct DownloadChanges {
    /// Queued, waiting for a ticket (`pending_downloads`).
    pub queued: Vec<BlobId>,
    /// No longer queued: started, ended, or left the queue.
    pub unqueued: Vec<BlobId>,
    /// Being downloaded (`downloading`).
    pub began: Vec<BlobId>,
    /// No longer being downloaded.
    pub ended: Vec<BlobId>,
    /// Downloaded: the device storage has them (`on_device`).
    pub arrived: Vec<BlobId>,
}

impl DownloadChanges {
    pub fn is_empty(&self) -> bool {
        self.queued.is_empty()
            && self.unqueued.is_empty()
            && self.began.is_empty()
            && self.ended.is_empty()
            && self.arrived.is_empty()
    }
}

/// Catalog estimates for removing a scope's local audio files.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct RemovalCounts {
    pub scope_tracks: u32,
    pub local_tracks: u32,
    pub tracks: u32,
    pub bytes: u64,
    pub last_copies: u32,
    pub auto_kept: u32,
    pub playing: bool,
}

/// How collections are grouped, for [`Catalog::stored_collections`](crate::Catalog::stored_collections).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CollectionKind {
    Album,
    /// By artist named on a track, as `TrackFilter::Artists`.
    Artist,
    Tag,
}

/// A collection some of whose audio files are on this device.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoredCollection {
    /// An `AlbumId`, `ArtistId` or `TagId`, as its kind says.
    pub id: String,
    pub name: String,
    pub files: CollectionFiles,
}

/// Totals over all tracks matching a listing filter.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ListingTotals {
    /// Of the tracks whose length is known.
    pub duration_seconds: u64,
    /// The audio files this device reported having.
    pub downloaded_bytes: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Tag {
    pub description: Option<String>,
    pub image: (BlobId, u64),
    pub id: TagId,
    /// The name as written by the user.
    pub name: String,
    /// What to show: `name`, or `name - 1` when an older tag has the same
    /// name (ADR 0001).
    pub display_name: String,
}

/// What a file is to a track.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum FileRole {
    Audio,
    Cover,
}

/// A file a track needs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NeededFile {
    pub blob_id: BlobId,
    pub role: FileRole,
    pub size_bytes: u64,
}

/// One optimistic field edit. Optional fields carry `None` inside `TrackValue`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TrackEdit {
    pub track: TrackId,
    pub field: tape_core::ops::TrackField,
    pub before: tape_core::ops::TrackValue,
    pub after: tape_core::ops::TrackValue,
}
#[derive(Debug, Clone, Default)]
pub struct EditResult {
    pub written: usize,
    pub conflicts: Vec<(TrackId, tape_core::ops::TrackField)>,
}
impl Track {
    /// The name its album is grouped under: the album artist, else the first
    /// artist; empty for neither.
    pub fn album_credit(&self) -> &str {
        self.album_artist
            .as_deref()
            .or_else(|| self.artists.first().map(|artist| artist.name.as_str()))
            .unwrap_or_default()
    }

    /// The browsing ids of its artists; the unknown artist's for an empty list.
    pub fn artist_ids(&self) -> Vec<ArtistId> {
        artist_links(&self.artists)
            .into_iter()
            .map(|link| link.id)
            .collect()
    }

    pub fn field(&self, field: tape_core::ops::TrackField) -> tape_core::ops::TrackValue {
        use tape_core::ops::{Cover, TrackField as F, TrackValue as V};
        match field {
            F::Title => V::Title(self.title.clone()),
            F::Artists => V::Artists(self.artists.clone()),
            F::Album => V::Album(self.album.clone()),
            F::AlbumArtist => V::AlbumArtist(self.album_artist.clone()),
            F::AlbumArtistSortName => V::AlbumArtistSortName(self.album_artist_sort_name.clone()),
            F::TrackNumber => V::TrackNumber(self.track_number),
            F::DiscNumber => V::DiscNumber(self.disc_number),
            F::Year => V::Year(self.year),
            F::Cover => V::Cover(
                self.cover_art
                    .zip(self.cover_art_size_bytes)
                    .map(|(blob, size)| Cover { blob, size }),
            ),
            F::Loudness => V::Loudness(self.loudness),
        }
    }
}
