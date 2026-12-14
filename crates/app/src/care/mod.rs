//! Read-only, deterministic library checks, one module each. No network calls
//! and no mutations.
use crate::{
    CareReport, Finding, FindingKind, Fix, FixInput, TrackEdit, TrackField as F, TrackValue as V,
};
use std::collections::{BTreeMap, BTreeSet};
use tape_catalog::Track;
use tape_core::ops::BlobId;

mod artist_sort;
mod duplicates;
mod low_res_cover;
mod missing;
mod similar_names;
mod split_album;
mod split_artists;
mod text;
mod title_fields;
mod title_guests;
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
    let known: BTreeSet<&str> = tracks.iter().flat_map(credits).collect();
    for mut album in albums.into_values() {
        // Field extraction rewrites every title. Noise cleanup only claims the
        // titles it changes, leaving other tracks available for guest credits.
        if let Some(fields) = title_fields::check(&album) {
            findings.push(fields);
            continue;
        }
        if let Some(noise) = title_noise::check(&album) {
            let changed: BTreeSet<_> = noise.tracks.iter().collect();
            album.retain(|t| !changed.contains(&t.id));
            findings.push(noise);
        }
        findings.extend(title_guests::check(&album, &known));
    }
    // These edit a track's artists like the next two: applying one finding
    // makes the others that cover the track stale, and the app rejects a
    // stale edit (`before` no longer matches); a new scan recomputes them.
    split_artists::check(tracks, &known, &mut findings);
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

/// The names that credit `track`: its artists and its album artist.
fn credits(track: &Track) -> impl Iterator<Item = &str> {
    track.artists.names().chain(track.album_artist.as_deref())
}

/// An edit of `field` of `track`: `before` as it is now.
fn edit(track: &Track, field: F, after: V) -> TrackEdit {
    TrackEdit {
        track: track.id.clone(),
        field,
        before: track.field(field),
        after,
    }
}

#[cfg(test)]
mod tests;
