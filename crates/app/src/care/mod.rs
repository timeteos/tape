//! Read-only, deterministic library checks, one module each. No network calls
//! and no mutations.
use crate::{
    CareReport, Finding, FindingKind, Fix, FixInput, TrackEdit, TrackField as F, TrackValue as V,
};
use std::collections::BTreeMap;
use tape_catalog::Track;
use tape_core::ops::BlobId;

mod artist_sort;
mod duplicates;
mod low_res_cover;
mod missing;
mod similar_names;
mod split_album;
mod text;
mod title_fields;
mod title_noise;
#[cfg(feature = "online-lookup")]
pub(crate) mod track_order;

/// `covers`: the width and height of the covers on this device.
pub(crate) fn scan(tracks: &[Track], covers: &BTreeMap<BlobId, (u32, u32)>) -> CareReport {
    let mut findings = Vec::new();
    let mut albums: BTreeMap<&str, Vec<&Track>> = BTreeMap::new();
    for t in tracks {
        albums.entry(&t.album_id.0).or_default().push(t);
    }
    missing::check(&albums, &mut findings);
    low_res_cover::check(&albums, covers, &mut findings);
    for album in albums.values() {
        // Both rewrite titles, and two findings editing the same title would conflict.
        findings.extend(title_fields::check(album).or_else(|| title_noise::check(album)));
    }
    similar_names::check(tracks, &mut findings);
    artist_sort::check(tracks, &mut findings);
    split_album::check(tracks, &mut findings);
    duplicates::check(tracks, &mut findings);
    CareReport {
        scanned: tracks.len(),
        findings,
    }
}

/// "1 track", "16 tracks".
fn tracks_text(count: usize) -> String {
    format!("{count} track{}", if count == 1 { "" } else { "s" })
}

/// An edit of `field` of `track`: `before` as it is now.
fn edit(track: &Track, field: F, after: Option<V>) -> TrackEdit {
    TrackEdit {
        track: track.id.clone(),
        field,
        before: track.field(field),
        after,
    }
}

#[cfg(test)]
mod tests;
