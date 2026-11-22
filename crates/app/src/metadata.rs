//! Desktop editing and library-care API. All mutations still use the replicated catalog.
use crate::{AppResult, TapeApp};
use std::path::PathBuf;
pub use tape_catalog::{EditResult, TrackEdit};
use tape_core::TrackId;
use tape_core::ops::BlobId;
pub use tape_core::ops::{TrackField, TrackValue};

#[derive(Debug, Clone)]
pub struct TrackDetails {
    pub track: tape_catalog::Track,
    pub artwork_path: Option<PathBuf>,
    pub local: bool,
    pub audio_properties: Option<tape_core::import::AudioProperties>,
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
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FindingKind {
    MissingInfo,
    MissingYear,
    MissingTrackNumber,
    CheckInfo,
    ArtistNames,
    MissingCover,
    Duplicates,
}
#[derive(Debug, Clone)]
pub struct Finding {
    pub key: String,
    pub kind: FindingKind,
    pub tracks: Vec<TrackId>,
    pub subject: String,
    pub reason: String,
    pub changes: Vec<TrackEdit>,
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
        self.inner
            .runtime
            .spawn(async move {
                let mut result = Vec::new();
                for id in ids {
                    let track =
                        state.library.catalog.track(&id).await?.ok_or_else(|| {
                            crate::AppError::Invalid("Track no longer exists".into())
                        })?;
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
                    let original = if let Some(blob) = track.cover_art {
                        state.library.files.locate(blob).await?
                    } else {
                        None
                    };
                    let artwork_path = state.library.artwork_path_for_view(
                        track.cover_art.as_ref(),
                        original,
                        256,
                    );
                    result.push(TrackDetails {
                        track,
                        artwork_path,
                        local,
                        audio_properties,
                    });
                }
                Ok(result)
            })
            .await
            .map_err(|e| crate::AppError::Failed(e.to_string()))?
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
        self.inner
            .runtime
            .spawn(async move {
                let mut found = Vec::with_capacity(ids.len());
                for id in ids {
                    let track =
                        state.library.catalog.track(&id).await?.ok_or_else(|| {
                            crate::AppError::Invalid("Track no longer exists".into())
                        })?;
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
                                    .filter(tape_core::TrackFilter::Album(album_id)),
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
                    .map(|track| TrackDetails {
                        track,
                        artwork_path: None,
                        local: false,
                        audio_properties: None,
                    })
                    .collect())
            })
            .await
            .map_err(|e| crate::AppError::Failed(e.to_string()))?
    }

    /// Snapshot all occurrences of a credit, including album-only credits.
    pub async fn artist_credit_details(&self, name: String) -> AppResult<Vec<TrackDetails>> {
        let state = self.app_state()?;
        self.inner
            .runtime
            .spawn(async move {
                let tracks = state
                    .library
                    .catalog
                    .tracks(tape_core::TrackQuery::new())
                    .await?;
                let details: Vec<_> = tracks
                    .into_iter()
                    .filter(|track| {
                        track.artist == name || track.album_artist.as_deref() == Some(&name)
                    })
                    .map(|track| TrackDetails {
                        track,
                        artwork_path: None,
                        local: false,
                        audio_properties: None,
                    })
                    .collect();
                if details.is_empty() {
                    return Err(crate::AppError::Invalid(
                        "This artist credit no longer exists".into(),
                    ));
                }
                Ok(details)
            })
            .await
            .map_err(|e| crate::AppError::Failed(e.to_string()))?
    }

    /// The original file of a cover, `None` if it is not on this device. A
    /// file that is there but cannot be read as an image is an error.
    pub async fn cover_details(&self, blob: BlobId) -> AppResult<Option<CoverDetails>> {
        let state = self.app_state()?;
        self.inner
            .runtime
            .spawn(async move {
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
            .map_err(|e| crate::AppError::Failed(e.to_string()))?
    }
    pub async fn edit_tracks(&self, edits: Vec<TrackEdit>) -> AppResult<EditResult> {
        let state = self.app_state()?;
        self.inner
            .runtime
            .spawn(async move {
                let result = state.library.catalog.edit_tracks(edits).await?;
                state.data_changed();
                Ok(result)
            })
            .await
            .map_err(|e| crate::AppError::Failed(e.to_string()))?
    }
    /// Validate and place artwork before a subsequent metadata patch. No track is edited here.
    pub async fn prepare_cover(&self, path: PathBuf) -> AppResult<TrackValue> {
        let (blob, size) = self.prepare_image(path).await?;
        Ok(TrackValue::Cover { blob, size })
    }

    /// Validate and place an image as artwork (a track's cover, a tag's
    /// image): its blob and size.
    pub(crate) async fn prepare_image(&self, path: PathBuf) -> AppResult<(BlobId, u64)> {
        let state = self.app_state()?;
        let importer = self
            .inner
            .services
            .importer
            .clone()
            .ok_or(crate::AppError::Unavailable(
                "Artwork editing is unavailable on this device",
            ))?;
        let scratch = self.inner.config.import_scratch();
        self.inner
            .runtime
            .spawn(async move {
                let file =
                    tokio::task::spawn_blocking(move || importer.prepare_image(&path, &scratch))
                        .await
                        .map_err(|e| crate::AppError::Failed(e.to_string()))?
                        .map_err(|e| crate::AppError::Invalid(e.to_string()))?;
                crate::files::imports::place(
                    &state.library,
                    &file,
                    crate::files::imports::Kind::Cover,
                )
                .await?;
                Ok((file.blob, file.size))
            })
            .await
            .map_err(|e| crate::AppError::Failed(e.to_string()))?
    }
    pub async fn scan_library(&self) -> AppResult<CareReport> {
        let state = self.app_state()?;
        self.inner
            .runtime
            .spawn(async move {
                let tracks = state
                    .library
                    .catalog
                    .tracks(tape_core::TrackQuery::new())
                    .await?;
                Ok(crate::care::scan(&tracks))
            })
            .await
            .map_err(|e| crate::AppError::Failed(e.to_string()))?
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
pub use tape_lookup::{AlbumYearCandidate, CoverCandidate, ReleaseTrack, ReleaseTracklist};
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

    /// A cancel-on-drop stream of preview candidates, on the app runtime.
    pub fn search_cover_previews(
        &self,
        artist: String,
        album: String,
    ) -> AppResult<tokio::sync::mpsc::UnboundedReceiver<AppResult<CoverCandidate>>> {
        self.app_state()?;
        let cache = self.inner.config.files_path.join("lookup-cache");
        let (tx, rx) = tokio::sync::mpsc::unbounded_channel();
        self.inner.runtime.spawn(async move {
            let search = async {
                tape_lookup::Lookup::new(cache)
                    .map_err(crate::AppError::Failed)?
                    .find_covers_with_progress(&artist, &album, |candidate| {
                        let _ = tx.send(Ok(candidate));
                    })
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

    pub async fn download_cover(&self, candidate: CoverCandidate) -> AppResult<PathBuf> {
        self.app_state()?;
        let cache = self.inner.config.files_path.join("lookup-cache");
        self.inner
            .runtime
            .spawn(async move {
                tape_lookup::Lookup::new(cache)
                    .map_err(crate::AppError::Failed)?
                    .download_cover(&candidate)
                    .await
                    .map_err(crate::AppError::Failed)
            })
            .await
            .map_err(|e| crate::AppError::Failed(e.to_string()))?
    }
}
