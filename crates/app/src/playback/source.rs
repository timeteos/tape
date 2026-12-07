//! What `Playback` reads a library through: the catalog for the tracks,
//! the device storage for their files (ADR 0007, section 4).

use std::future::Future;
use std::path::Path;
use std::pin::Pin;

use tape_core::{TrackFilter, TrackQuery, ops};
use tape_player::{Item, Tracks};

use crate::runtime::RuntimeNode;
use crate::{DeviceSettings, Library, SYSTEM_ARTWORK_EDGE, duration_ms};

pub(crate) struct LibraryTracks {
    pub(crate) library: Library,
    /// Read for each item: a change applies from the next window.
    pub(crate) settings: RuntimeNode<DeviceSettings>,
}

impl LibraryTracks {
    /// The item of `track`, if its audio file is here. Nothing else is
    /// ever played: a track not downloaded has no item.
    pub(crate) async fn item(&self, track: ops::TrackId) -> Option<Item> {
        let row = self
            .library
            .catalog
            .tracks(TrackQuery::new().filter(TrackFilter::Ids(vec![track.into()])))
            .await
            .ok()?
            .pop()?;
        // Locating it keeps the storage true: a file gone is marked
        // missing (ADR 0005, section 3).
        let path = self.library.files.locate(row.blob_id).await.ok()??;
        let cover = match &row.cover_art {
            Some(cover) => {
                let original = self
                    .library
                    .local_files([cover])
                    .await
                    .ok()?
                    .path(Some(cover));
                self.library
                    .artwork_lookup()
                    .get(Some(cover), original)
                    .and_then(|artwork| artwork.path(SYSTEM_ARTWORK_EDGE).map(Path::to_path_buf))
            }
            None => None,
        };
        // The gain is that of the album (ADR 0007): an item's gain is the
        // same as its neighbours' in an album.
        let loudness = if self.settings.read(|settings| settings.volume_normalization) {
            let track = tape_core::TrackId::from(track);
            self.library
                .catalog
                .playback_loudness(&track)
                .await
                .ok()
                .flatten()
        } else {
            None
        };
        Some(Item {
            id: 0,
            track,
            path,
            title: row.title,
            artist: row.artist,
            album: row.album,
            cover,
            duration_ms: Some(duration_ms(row.duration_seconds)),
            gain: loudness.map_or(1.0, |loudness| loudness.gain() as f32),
        })
    }
}

impl Tracks for LibraryTracks {
    fn item<'a>(
        &'a self,
        track: ops::TrackId,
    ) -> Pin<Box<dyn Future<Output = Option<Item>> + Send + 'a>> {
        Box::pin(LibraryTracks::item(self, track))
    }
}
