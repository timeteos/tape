//! Metadata editing and library care. Mutations use the replicated catalog.
use crate::{AppResult, TapeApp};
use std::collections::BTreeSet;
use std::path::PathBuf;
pub use tape_catalog::{EditResult, Track, TrackEdit};
use tape_core::TrackId;
use tape_core::ops::{BlobId, TrackArtists};
pub use tape_core::ops::{TrackField, TrackValue};

#[derive(Debug, Clone)]
pub struct TrackDetails {
    pub track: Track,
    pub artwork: Option<crate::Artwork>,
    pub local: bool,
    pub audio_properties: Option<tape_core::import::AudioProperties>,
}
impl TrackDetails {
    fn metadata_only(track: Track) -> Self {
        Self {
            track,
            artwork: None,
            local: false,
            audio_properties: None,
        }
    }
}

/// Current photos of an artist, as the metadata editor loads them.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ArtistImageDetails {
    pub image: Option<BlobId>,
    pub avatar_artwork: Option<crate::Artwork>,
    pub banner: Option<BlobId>,
    pub banner_artwork: Option<crate::Artwork>,
}

/// The original file of a cover, on this device.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CoverDetails {
    pub path: PathBuf,
    pub width: u32,
    pub height: u32,
    pub size_bytes: u64,
    /// Upper case, as in "JPEG"; `None` when the image crate does not know it.
    pub format: Option<String>,
}
/// A cover whose shorter side has fewer pixels is low resolution.
pub const MIN_COVER_SIDE: u32 = 500;
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FindingKind {
    MissingInfo,
    MissingYear,
    MissingTrackNumber,
    MissingCover,
    LowResCover,
    TitleFields,
    TitleNoise,
    TitleGuests,
    SimilarNames,
    ArtistSort,
    SplitArtists,
    SplitAlbum,
    Duplicates,
}
/// The correction a card offers.
#[derive(Debug, Clone)]
pub struct Fix {
    /// The button: "Clean 12 titles"; with an `input`, a verb ("Rename artist")
    /// that the card completes with the tracks the typed value changes.
    pub action: String,
    /// Written as they are.
    pub changes: Vec<TrackEdit>,
    /// A value the user can correct before applying.
    pub input: Option<FixInput>,
}
/// A value typed on a card, written to `edits`.
#[derive(Debug, Clone, Default)]
pub struct FixInput {
    /// "Sort name", "Artist name", "Album name", "Year", "Album artist".
    pub label: String,
    /// The suggested value; empty when there is none.
    pub value: String,
    /// A line under the field, e.g. "Only changes the A–Z order; the name shown stays “X”."
    pub hint: Option<String>,
    /// Values to choose from, with their track count (the spellings of a name).
    pub suggestions: Vec<(String, usize)>,
    /// Edits whose `after` is replaced by the typed text, parsed for their own
    /// field. Generated with `after` set to the suggestion, or `None` when
    /// `value` is empty.
    pub edits: Vec<TrackEdit>,
    /// For each of `edits` that rewrites `Artists`, what the typed text is in
    /// it; `None`, or missing, for the others.
    pub artist_texts: Vec<Option<ArtistText>>,
}

/// What a text typed on a card is in an edit of a track's artists.
#[derive(Debug, Clone)]
pub enum ArtistText {
    /// The new name of the entries called these; where an entry has no sort
    /// name, the `Some` kept as its sort name.
    Names(Vec<(String, Option<String>)>),
    /// The sort name of the entry with this name.
    SortName(String),
}

impl FixInput {
    /// The value the typed `text` gives the edit `index` of `edits`, when
    /// that edit rewrites artists; `None` when `text` is the value of the
    /// edit's field, for the caller to parse.
    pub fn artists_value(&self, index: usize, text: &str) -> Option<TrackValue> {
        let text = text.trim();
        let kind = self.artist_texts.get(index)?.as_ref()?;
        let TrackValue::Artists(before) = &self.edits.get(index)?.before else {
            return None;
        };
        Some(TrackValue::Artists(kind.apply(before, text)))
    }
}

impl ArtistText {
    /// `artists` with the text typed as this says.
    pub(crate) fn apply(&self, artists: &TrackArtists, text: &str) -> TrackArtists {
        let mut artists = artists.clone();
        match self {
            ArtistText::Names(from) => {
                for (name, sort_name) in from {
                    artists.rename(name, text);
                    let unsorted = artists
                        .iter()
                        .any(|artist| artist.name == text && artist.sort_name.is_none());
                    if unsorted && sort_name.is_some() {
                        artists.set_sort_name(text, sort_name.clone());
                    }
                }
            }
            ArtistText::SortName(name) => artists.set_sort_name(name, Some(text.to_owned())),
        }
        artists
    }
}
#[derive(Debug, Clone)]
pub struct Finding {
    pub key: String,
    pub kind: FindingKind,
    pub tracks: Vec<TrackId>,
    pub subject: String,
    pub reason: String,
    /// `None` when the user must correct it elsewhere.
    pub fix: Option<Fix>,
    pub exact: bool,
}
#[derive(Debug, Clone, Default)]
pub struct CareReport {
    pub scanned: usize,
    pub findings: Vec<Finding>,
}
impl TapeApp {
    pub async fn track_details(&self, ids: Vec<TrackId>) -> AppResult<Vec<TrackDetails>> {
        let state = self.app_state()?;
        let importer = self.inner.services.importer.clone();
        self.on_app_runtime(async move {
            let mut result = Vec::new();
            for id in ids {
                let track = state
                    .library
                    .catalog
                    .track(&id)
                    .await?
                    .ok_or_else(|| crate::AppError::Invalid("Track no longer exists".into()))?;
                let path = state.library.files.locate(track.blob_id).await?;
                let local = path.is_some();
                let audio_properties = match (path, importer.clone()) {
                    (Some(path), Some(importer)) => {
                        tokio::task::spawn_blocking(move || importer.audio_properties(&path))
                            .await
                            .ok()
                            .flatten()
                    }
                    _ => None,
                };
                // Locating keeps the cover's row true before it is read.
                if let Some(blob) = track.cover_art {
                    state.library.files.locate(blob).await?;
                }
                let cover_files = state.library.local_files(track.cover_art.iter()).await?;
                let artwork = state
                    .library
                    .artwork_lookup()
                    .get(track.cover_art.as_ref(), &cover_files);
                result.push(TrackDetails {
                    track,
                    artwork,
                    local,
                    audio_properties,
                });
            }
            Ok(result)
        })
        .await
    }
    /// Loads the tracks for the track-order editor: all tracks of the album when
    /// every finding track belongs to the same named album, otherwise only the
    /// finding's tracks. Sorted in album display order (numbered first, then title).
    pub async fn album_track_order_details(
        &self,
        ids: Vec<TrackId>,
    ) -> AppResult<Vec<TrackDetails>> {
        if ids.is_empty() {
            return Err(crate::AppError::Invalid("No tracks to edit".into()));
        }
        let state = self.app_state()?;
        self.on_app_runtime(async move {
            let mut found = Vec::with_capacity(ids.len());
            for id in ids {
                let track = state
                    .library
                    .catalog
                    .track(&id)
                    .await?
                    .ok_or_else(|| crate::AppError::Invalid("Track no longer exists".into()))?;
                found.push(track);
            }
            let album_id = found
                .first()
                .filter(|first| {
                    first.album.is_some()
                        && found.iter().all(|track| track.album_id == first.album_id)
                })
                .map(|first| first.album_id.clone());
            let mut tracks = match album_id {
                Some(album_id) => {
                    state
                        .library
                        .catalog
                        .tracks(
                            tape_core::TrackQuery::new()
                                .filter(tape_core::TrackFilter::album(album_id)),
                        )
                        .await?
                }
                None => found,
            };
            tracks.sort_by(|a, b| {
                (
                    a.disc_number.unwrap_or(u32::MAX),
                    a.track_number.unwrap_or(u32::MAX),
                    a.title.to_lowercase(),
                    a.id.0.as_str(),
                )
                    .cmp(&(
                        b.disc_number.unwrap_or(u32::MAX),
                        b.track_number.unwrap_or(u32::MAX),
                        b.title.to_lowercase(),
                        b.id.0.as_str(),
                    ))
            });
            Ok(tracks
                .into_iter()
                .map(TrackDetails::metadata_only)
                .collect())
        })
        .await
    }

    /// Snapshot all occurrences of a credit, including album-only credits.
    pub async fn artist_credit_details(&self, name: String) -> AppResult<Vec<TrackDetails>> {
        let state = self.app_state()?;
        self.on_app_runtime(async move {
            let artist = tape_core::ArtistId(format!("artist:{name}"));
            let filter = tape_core::TrackFilter::Or(vec![
                tape_core::TrackFilter::artist(artist.clone()),
                tape_core::TrackFilter::AlbumArtists(vec![artist]),
            ]);
            let tracks = state
                .library
                .catalog
                .tracks(tape_core::TrackQuery::new().filter(filter))
                .await?;
            let details: Vec<_> = tracks
                .into_iter()
                .map(TrackDetails::metadata_only)
                .collect();
            if details.is_empty() {
                return Err(crate::AppError::Invalid(
                    "This artist credit no longer exists".into(),
                ));
            }
            Ok(details)
        })
        .await
    }

    /// The original file of a cover, `None` if it is not on this device. A
    /// file that is there but cannot be read as an image is an error.
    pub async fn cover_details(&self, blob: BlobId) -> AppResult<Option<CoverDetails>> {
        let state = self.app_state()?;
        self.on_app_runtime(async move {
            let Some(path) = state.library.files.locate(blob).await? else {
                return Ok(None);
            };
            tokio::task::spawn_blocking(move || {
                let failed = |error: &dyn std::fmt::Display| {
                    crate::AppError::Failed(format!("cannot read the cover: {error}"))
                };
                let size_bytes = std::fs::metadata(&path).map_err(|e| failed(&e))?.len();
                // The stored file may have no extension: the format is guessed from its content.
                let reader = image::ImageReader::open(&path)
                    .and_then(|reader| reader.with_guessed_format())
                    .map_err(|e| failed(&e))?;
                let format = reader
                    .format()
                    .map(|format| format!("{format:?}").to_uppercase());
                let (width, height) = reader.into_dimensions().map_err(|e| failed(&e))?;
                Ok(Some(CoverDetails {
                    path,
                    width,
                    height,
                    size_bytes,
                    format,
                }))
            })
            .await
            .map_err(|e| crate::AppError::Failed(e.to_string()))?
        })
        .await
    }
    pub async fn edit_tracks(&self, edits: Vec<TrackEdit>) -> AppResult<EditResult> {
        let state = self.app_state()?;
        self.on_app_runtime(async move {
            let result = state.library.catalog.edit_tracks(edits).await?;
            state.data_changed();
            Ok(result)
        })
        .await
    }
    /// Renames the artist `from` to `to` everywhere: in every track's artists
    /// and album artist (ADR 0017). Returns the number of tracks changed.
    pub async fn rename_artist(&self, from: String, to: String) -> AppResult<usize> {
        let state = self.app_state()?;
        self.on_app_runtime(async move {
            let changed = state.library.catalog.rename_artist(&from, &to).await?;
            state.data_changed();
            Ok(changed)
        })
        .await
    }

    /// Current photos of an artist, with their resolved local paths.
    pub async fn artist_image_details(
        &self,
        artist_id: tape_core::ArtistId,
    ) -> AppResult<ArtistImageDetails> {
        let state = self.app_state()?;
        self.on_app_runtime(async move {
            let images = state
                .library
                .catalog
                .artist_images_by_ids(std::slice::from_ref(&artist_id))
                .await?
                .remove(&artist_id)
                .unwrap_or_default();
            let local = state
                .library
                .local_files(images.image.iter().chain(images.banner.iter()))
                .await?;
            let (avatar_artwork, banner_artwork) = {
                let mut lookup = state.library.artwork_lookup();
                (
                    lookup.get(images.image.as_ref(), &local),
                    lookup.get(images.banner.as_ref(), &local),
                )
            };
            Ok(ArtistImageDetails {
                image: images.image,
                avatar_artwork,
                banner: images.banner,
                banner_artwork,
            })
        })
        .await
    }

    /// Set or clear one photo slot on an artist, placing a local image first.
    pub async fn set_artist_image(
        &self,
        artist: tape_core::ArtistId,
        slot: crate::ArtistImageSlot,
        image: Option<PathBuf>,
    ) -> AppResult<()> {
        let state = self.app_state()?;
        let image = match image {
            Some(path) => {
                let (blob, size) = self.prepare_image(path).await?;
                Some(tape_core::ops::Cover { blob, size })
            }
            None => None,
        };
        self.on_app_runtime(async move {
            let value = match slot {
                crate::ArtistImageSlot::Default => tape_core::ops::ArtistValue::Image(image),
                crate::ArtistImageSlot::Banner => tape_core::ops::ArtistValue::Banner(image),
            };
            let op = tape_core::ops::OperationKind::SetArtistField { artist, value };
            state.library.catalog.write(vec![op]).await?;
            state.data_changed();
            Ok(())
        })
        .await
    }

    /// Validate and place artwork before a subsequent metadata patch. No track is edited here.
    pub async fn prepare_cover(&self, path: PathBuf) -> AppResult<TrackValue> {
        let (blob, size) = self.prepare_image(path).await?;
        Ok(TrackValue::Cover(Some(tape_core::ops::Cover {
            blob,
            size,
        })))
    }

    /// Validate and store artwork, returning its blob and byte size.
    pub(crate) async fn prepare_image(&self, path: PathBuf) -> AppResult<(BlobId, u64)> {
        self.place_picture(move |scratch| crate::files::images::prepare(&path, scratch))
            .await
    }

    /// Generate and store a new picture (random family and seed).
    pub(crate) async fn generated_image(&self) -> AppResult<(BlobId, u64)> {
        self.place_picture(crate::files::images::generate).await
    }

    /// Generate a new picture (random family and seed) as a PNG in the import
    /// scratch folder, to show before it is chosen. It is not placed in the
    /// library: setting it as an image copies it.
    pub async fn generate_picture(&self) -> AppResult<PathBuf> {
        let scratch = self.inner.config.import_scratch();
        self.on_app_runtime(async move {
            let file =
                tokio::task::spawn_blocking(move || crate::files::images::generate(&scratch))
                    .await
                    .map_err(|e| crate::AppError::Failed(e.to_string()))??;
            Ok(file.path)
        })
        .await
    }

    /// Make a picture ready on a blocking thread, then place it in the library.
    async fn place_picture(
        &self,
        make: impl FnOnce(&std::path::Path) -> AppResult<tape_core::import::PreparedFile>
        + Send
        + 'static,
    ) -> AppResult<(BlobId, u64)> {
        let state = self.app_state()?;
        let scratch = self.inner.config.import_scratch();
        self.on_app_runtime(async move {
            let file = tokio::task::spawn_blocking(move || make(&scratch))
                .await
                .map_err(|e| crate::AppError::Failed(e.to_string()))??;
            crate::files::imports::place(&state.library, &file, crate::files::imports::Kind::Cover)
                .await?;
            Ok((file.blob, file.size))
        })
        .await
    }

    pub async fn scan_library(&self) -> AppResult<CareReport> {
        let state = self.app_state()?;
        self.on_app_runtime(async move {
            let tracks = state
                .library
                .catalog
                .tracks(tape_core::TrackQuery::new())
                .await?;
            // Cover sizes: only those on this device, read from the image header.
            let blobs: BTreeSet<BlobId> = tracks.iter().filter_map(|t| t.cover_art).collect();
            let mut paths = Vec::new();
            for blob in blobs {
                if let Some(path) = state.library.files.locate(blob).await? {
                    paths.push((blob, path));
                }
            }
            tokio::task::spawn_blocking(move || {
                let covers = paths
                    .into_iter()
                    .filter_map(|(blob, path)| {
                        let reader = image::ImageReader::open(path).ok()?;
                        Some((
                            blob,
                            reader.with_guessed_format().ok()?.into_dimensions().ok()?,
                        ))
                    })
                    .collect();
                crate::care::scan(&tracks, &covers)
            })
            .await
            .map_err(|e| crate::AppError::Failed(e.to_string()))
        })
        .await
    }
}

/// Online metadata and artwork lookup: desktop only (ADR 0011). Builds without
/// the feature, mobile's, have neither the types nor the methods.
#[cfg(feature = "online-lookup")]
pub use crate::care::track_order::{
    TrackOrderAssignment, TrackOrderCandidate, TrackOrderResolution, match_release_tracklist,
    resolve_tracklist_candidates,
};
#[cfg(feature = "online-lookup")]
pub use tape_lookup::{
    ARTIST_IMAGE_SOURCES, AlbumYearCandidate, COVER_SOURCES, CoverCandidate, CoverSearchSummary,
    CoverSource, ReleaseTrack, ReleaseTracklist,
};
/// What a bulk artist-photo fill publishes as it processes missing artists.
#[cfg(feature = "online-lookup")]
#[derive(Debug, Clone)]
pub enum ArtistImageFillEvent {
    Started {
        total: usize,
    },
    Progress {
        done: usize,
        total: usize,
        artist_name: String,
        updated: usize,
        not_found: usize,
        failed: usize,
    },
    Done(ArtistImageFillSummary),
}

#[cfg(feature = "online-lookup")]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ArtistImageFillSummary {
    pub total: usize,
    pub updated: usize,
    pub not_found: usize,
    pub failed: usize,
}

/// What a cover search publishes.
#[cfg(feature = "online-lookup")]
#[derive(Debug, Clone)]
pub enum CoverSearchEvent {
    Candidate(Box<CoverCandidate>),
    /// The search ended.
    Done(CoverSearchSummary),
}
#[cfg(feature = "online-lookup")]
impl TapeApp {
    pub fn search_album_years(
        &self,
        artist: String,
        album: String,
    ) -> AppResult<tokio::sync::oneshot::Receiver<AppResult<Vec<AlbumYearCandidate>>>> {
        self.app_state()?;
        let cache = self.inner.config.files_path.join("lookup-cache");
        let (mut tx, rx) = tokio::sync::oneshot::channel();
        self.inner.runtime.spawn(async move {
            let search = async {
                tape_lookup::Lookup::new(cache)
                    .map_err(crate::AppError::Failed)?
                    .find_album_years(&artist, &album)
                    .await
                    .map_err(crate::AppError::Failed)
            };
            let result = tokio::select! {
                _ = tx.closed() => return,
                result = search => result,
            };
            let _ = tx.send(result);
        });
        Ok(rx)
    }

    /// A cancel-on-drop stream of release tracklist candidates, on the app runtime.
    pub fn search_album_tracklists(
        &self,
        artist: String,
        album: String,
        expected_track_count: Option<u32>,
    ) -> AppResult<tokio::sync::mpsc::UnboundedReceiver<AppResult<ReleaseTracklist>>> {
        self.app_state()?;
        let cache = self.inner.config.files_path.join("lookup-cache");
        let (tx, rx) = tokio::sync::mpsc::unbounded_channel();
        self.inner.runtime.spawn(async move {
            let search = async {
                tape_lookup::Lookup::new(cache)
                    .map_err(crate::AppError::Failed)?
                    .find_album_tracklists_with_progress(
                        &artist,
                        &album,
                        expected_track_count,
                        |candidate| {
                            let _ = tx.send(Ok(candidate));
                        },
                    )
                    .await
                    .map_err(crate::AppError::Failed)
            };
            tokio::select! {
                _ = tx.closed() => {},
                result = search => {
                    if let Err(error) = result { let _ = tx.send(Err(error)); }
                }
            }
        });
        Ok(rx)
    }

    /// A cancel-on-drop stream of preview candidates, on the app runtime. It
    /// ends with `Done`, unless the search itself failed.
    pub fn search_cover_previews(
        &self,
        artist: String,
        album: Option<String>,
    ) -> AppResult<tokio::sync::mpsc::UnboundedReceiver<AppResult<CoverSearchEvent>>> {
        self.app_state()?;
        let cache = self.inner.config.files_path.join("lookup-cache");
        let (tx, rx) = tokio::sync::mpsc::unbounded_channel();
        self.inner.runtime.spawn(async move {
            let search = async {
                let lookup = tape_lookup::Lookup::new(cache).map_err(crate::AppError::Failed)?;
                let publish = |candidate| {
                    let _ = tx.send(Ok(CoverSearchEvent::Candidate(Box::new(candidate))));
                };
                match album {
                    Some(album) => {
                        lookup
                            .find_covers_with_progress(&artist, &album, publish)
                            .await
                    }
                    None => {
                        lookup
                            .find_artist_images_with_progress(&artist, publish)
                            .await
                    }
                }
                .map_err(crate::AppError::Failed)
            };
            tokio::select! {
                _ = tx.closed() => {},
                result = search => {
                    let _ = tx.send(result.map(CoverSearchEvent::Done));
                }
            }
        });
        Ok(rx)
    }

    pub async fn download_cover(&self, candidate: CoverCandidate) -> AppResult<PathBuf> {
        self.app_state()?;
        let cache = self.inner.config.files_path.join("lookup-cache");
        self.on_app_runtime(async move {
            tape_lookup::Lookup::new(cache)
                .map_err(crate::AppError::Failed)?
                .download_cover(&candidate)
                .await
                .map_err(crate::AppError::Failed)
        })
        .await
    }

    /// Automatically fetch and store the first artist photo from the lookup API
    /// for every named artist that currently lacks a default photo. Dropping
    /// the returned receiver cancels remaining lookups cleanly.
    pub fn fill_missing_artist_images(
        &self,
    ) -> AppResult<tokio::sync::mpsc::UnboundedReceiver<AppResult<ArtistImageFillEvent>>> {
        let state = self.app_state()?;
        let cache = self.inner.config.files_path.join("lookup-cache");
        let scratch = self.inner.config.import_scratch();
        let (tx, rx) = tokio::sync::mpsc::unbounded_channel();
        self.inner.runtime.spawn(async move {
            let result = async {
                let lookup = tape_lookup::Lookup::new(cache).map_err(crate::AppError::Failed)?;
                let artists = state.library.catalog.artists_missing_image().await?;
                let total = artists.len();
                if tx
                    .send(Ok(ArtistImageFillEvent::Started { total }))
                    .is_err()
                {
                    return Ok(None);
                }
                let mut updated = 0usize;
                let mut not_found = 0usize;
                let mut failed = 0usize;
                for (index, artist) in artists.into_iter().enumerate() {
                    if tx.is_closed() {
                        return Ok(None);
                    }
                    let download = tokio::select! {
                        _ = tx.closed() => return Ok(None),
                        result = lookup.download_first_artist_image(&artist.name) => result,
                    };
                    match download {
                        Ok(Some(path)) => {
                            let scratch = scratch.clone();
                            let prepared = tokio::task::spawn_blocking(move || {
                                crate::files::images::prepare(&path, &scratch)
                            })
                            .await
                            .map_err(|e| crate::AppError::Failed(e.to_string()));
                            match prepared {
                                Ok(Ok(file)) => {
                                    let placed = crate::files::imports::place(
                                        &state.library,
                                        &file,
                                        crate::files::imports::Kind::Cover,
                                    )
                                    .await;
                                    match placed {
                                        Ok(()) => {
                                            let write = state
                                                .library
                                                .catalog
                                                .write(vec![
                                                    tape_core::ops::OperationKind::SetArtistField {
                                                        artist: artist.id.clone(),
                                                        value: tape_core::ops::ArtistValue::Image(
                                                            Some(tape_core::ops::Cover {
                                                                blob: file.blob,
                                                                size: file.size,
                                                            }),
                                                        ),
                                                    },
                                                ])
                                                .await;
                                            match write {
                                                Ok(_) => {
                                                    updated += 1;
                                                    state.data_changed();
                                                }
                                                Err(_) => failed += 1,
                                            }
                                        }
                                        Err(_) => failed += 1,
                                    }
                                }
                                Ok(Err(_)) | Err(_) => failed += 1,
                            }
                        }
                        Ok(None) => not_found += 1,
                        Err(_) => failed += 1,
                    }
                    if tx
                        .send(Ok(ArtistImageFillEvent::Progress {
                            done: index + 1,
                            total,
                            artist_name: artist.name,
                            updated,
                            not_found,
                            failed,
                        }))
                        .is_err()
                    {
                        return Ok(None);
                    }
                }
                Ok(Some(ArtistImageFillSummary {
                    total,
                    updated,
                    not_found,
                    failed,
                }))
            }
            .await;
            match result {
                Ok(Some(summary)) => {
                    let _ = tx.send(Ok(ArtistImageFillEvent::Done(summary)));
                }
                Ok(None) => {}
                Err(error) => {
                    let _ = tx.send(Err(error));
                }
            }
        });
        Ok(rx)
    }
}
