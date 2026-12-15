//! What a device tells Tape's developers about the open library, when its
//! settings allow it (`DeviceSettings::telemetry`, which the sender checks):
//! counts and pseudonymous ids, never names, titles or paths. The apps add their build
//! and system and send it to the telemetry endpoint, whose format is at the
//! top of `infra/ingest/telemetry/index.mjs`.

use serde::Serialize;
use tape_core::{LibraryId, TrackFilter};

use crate::AppResult;
use crate::state::app::AppState;

/// The library's part of a startup ping.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Telemetry {
    /// Drawn at random the first time this device makes a ping; used for
    /// nothing else.
    pub install_id: String,
    /// The library's id, hashed ([`library_hash`]): the same on every device
    /// of the library, without sending the id its devices sync with.
    pub library: String,
    pub tracks: u32,
    /// Tracks whose audio file is on this device.
    pub local_tracks: u32,
    /// The size of the library's audio files, counted per track.
    pub library_bytes: u64,
    /// The size of those on this device.
    pub local_bytes: u64,
    /// The operations in the library's log.
    pub operations: u64,
    /// The members of the library, this device included.
    pub devices: u32,
    /// The libraries on this device.
    pub libraries: u32,
    /// This device keeps the whole library (automatic downloads).
    pub auto_download_library: bool,
    /// The tags whose tracks this device keeps (automatic downloads).
    pub auto_download_tags: u32,
    /// The size of the disk the library's files go to, and its free space,
    /// when they can be read.
    pub disk_bytes: Option<u64>,
    pub disk_free_bytes: Option<u64>,
}

pub(crate) async fn collect(state: &AppState) -> AppResult<Telemetry> {
    let catalog = &state.library.catalog;
    let files = catalog.collection_files(&TrackFilter::All).await?;
    let operations = catalog.operation_count().await?;
    let store = &state.device.store;
    let library = &state.library.info.library_id;
    let (auto_download_library, auto_download_tags) = state.device.settings.read(|settings| {
        (
            settings.auto_download_libraries.contains(library),
            settings
                .auto_download_tags
                .get(library)
                .map_or(0, |tags| tags.len()),
        )
    });
    let folder = crate::files::downloads::files_folder(&state.library);
    Ok(Telemetry {
        install_id: store.telemetry_install_id().await?,
        library: library_hash(library),
        tracks: files.tracks,
        local_tracks: files.local,
        library_bytes: files.bytes,
        local_bytes: files.local_bytes,
        operations,
        devices: state.library_info.read(|info| info.devices.len()) as u32,
        libraries: store.libraries().await?.len() as u32,
        auto_download_library,
        auto_download_tags: auto_download_tags as u32,
        disk_bytes: folder.as_ref().and_then(|f| fs4::total_space(f).ok()),
        disk_free_bytes: folder.as_ref().and_then(|f| fs4::available_space(f).ok()),
    })
}

/// 16 hex digits of a keyed hash of the library's id.
pub(crate) fn library_hash(library: &LibraryId) -> String {
    let hash = blake3::derive_key("tape telemetry library id", library.0.as_bytes());
    hash[..8].iter().map(|byte| format!("{byte:02x}")).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_library_hash_is_sixteen_hex_digits_and_stable() {
        let library = LibraryId("9b1e1e0c-4d8a-4c55-9a64-3a1c4e2f0b7d".to_owned());
        let hash = library_hash(&library);
        assert_eq!(hash.len(), 16);
        assert!(hash.bytes().all(|byte| byte.is_ascii_hexdigit()));
        assert_eq!(hash, library_hash(&library));
        assert_ne!(hash, library_hash(&LibraryId("other".to_owned())));
    }
}
