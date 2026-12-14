//! A track's artist that is several artists written as one name: "Disiz & Theodora".
use super::text::{NAME_SEPARATORS, split_names};
use super::{F, Finding, FindingKind, Fix, Track, TrackEdit, V, edit};
use std::collections::{BTreeMap, BTreeSet};
use tape_core::{TrackArtist, TrackArtists};

/// `known`: every artist and album artist of the library. "Simon & Garfunkel"
/// is split only when "Simon" or "Garfunkel" is an artist on its own.
pub(super) fn check(tracks: &[Track], known: &BTreeSet<&str>, findings: &mut Vec<Finding>) {
    let mut entries: BTreeMap<&str, Vec<&Track>> = BTreeMap::new();
    for track in tracks {
        for name in track.artists.names() {
            entries.entry(name).or_default().push(track);
        }
    }
    for (entry, uses) in entries {
        let parts = split_names(entry, &NAME_SEPARATORS);
        if parts.len() < 2 || !parts.iter().any(|part| known.contains(part)) {
            continue;
        }
        let changes: Vec<TrackEdit> = uses
            .iter()
            .filter_map(|track| {
                let artists = split(&track.artists, entry, &parts)?;
                Some(edit(track, F::Artists, V::Artists(artists)))
            })
            .collect();
        if changes.is_empty() {
            continue;
        }
        findings.push(Finding {
            key: format!("split-artists:{entry}"),
            kind: FindingKind::SplitArtists,
            tracks: changes.iter().map(|change| change.track.clone()).collect(),
            subject: entry.into(),
            reason: format!("One artist name that holds {} artists", parts.len()),
            fix: Some(Fix {
                action: format!(
                    "Split into {} artists for {}",
                    parts.len(),
                    super::tracks_text(changes.len())
                ),
                changes,
                input: None,
            }),
            exact: false,
        });
    }
}

/// `artists` with `entry` replaced, at its place, by `parts`. The entry's sort
/// name was the joined text's, so it is dropped.
fn split(artists: &TrackArtists, entry: &str, parts: &[&str]) -> Option<TrackArtists> {
    let mut split: Vec<TrackArtist> = Vec::new();
    for artist in artists {
        if artist.name == entry {
            for part in parts {
                if !artists.contains(part) && !split.iter().any(|a| a.name == *part) {
                    split.push(TrackArtist::new(*part));
                }
            }
        } else {
            split.push(artist.clone());
        }
    }
    TrackArtists::new(split).ok()
}
