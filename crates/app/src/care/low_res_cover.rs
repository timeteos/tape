//! Album covers too small to look sharp: under `MIN_COVER_SIDE` pixels on a side.
use super::{BlobId, Finding, FindingKind, Track, tracks_text};
use crate::MIN_COVER_SIDE;
use std::collections::BTreeMap;

pub(super) fn check(
    albums: &BTreeMap<&str, Vec<&Track>>,
    covers: &BTreeMap<BlobId, (u32, u32)>,
    findings: &mut Vec<Finding>,
) {
    for (id, tracks) in albums {
        let mut small: BTreeMap<BlobId, Vec<&Track>> = BTreeMap::new();
        for t in tracks {
            if let Some(blob) = t.cover_art
                && covers
                    .get(&blob)
                    .is_some_and(|&(w, h)| w.min(h) < MIN_COVER_SIDE)
            {
                small.entry(blob).or_default().push(t);
            }
        }
        for (blob, tracks) in small {
            let (width, height) = covers[&blob];
            let first = tracks[0];
            findings.push(Finding {
                key: format!("low-res-cover:{id}:{blob}"),
                kind: FindingKind::LowResCover,
                tracks: tracks.iter().map(|t| t.id.clone()).collect(),
                subject: first
                    .album
                    .clone()
                    .unwrap_or_else(|| first.artists.display()),
                reason: format!(
                    "Low-resolution cover: {width} × {height} px · {}",
                    tracks_text(tracks.len())
                ),
                fix: None,
                exact: false,
            });
        }
    }
}
