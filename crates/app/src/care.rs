//! Read-only, deterministic library checks. No network calls and no mutations.
use crate::{CareReport, Finding, FindingKind, TrackEdit, TrackField as F, TrackValue as V};
use std::collections::{BTreeMap, BTreeSet};
use tape_catalog::Track;

mod titles;
#[cfg(feature = "online-lookup")]
pub(crate) mod track_order;

pub(crate) fn scan(tracks: &[Track]) -> CareReport {
    let mut report = CareReport {
        scanned: tracks.len(),
        findings: Vec::new(),
    };
    let mut missing: BTreeMap<(String, String), Vec<&Track>> = BTreeMap::new();
    let mut blobs: BTreeMap<String, Vec<&Track>> = BTreeMap::new();
    let mut album_names: BTreeMap<String, Vec<&Track>> = BTreeMap::new();
    let mut duplicates: BTreeMap<(String, String), Vec<&Track>> = BTreeMap::new();
    let mut albums: BTreeMap<_, Vec<&Track>> = BTreeMap::new();
    let mut artist_sorts: BTreeMap<&str, Vec<(&Track, F)>> = BTreeMap::new();
    for t in tracks {
        albums.entry(&t.album_id.0).or_default().push(t);
        if t.artist_sort_name.is_none() {
            artist_sorts
                .entry(&t.artist)
                .or_default()
                .push((t, F::Artist));
        }
        if t.album_artist_sort_name.is_none()
            && let Some(name) = t.album_artist.as_deref()
        {
            artist_sorts
                .entry(name)
                .or_default()
                .push((t, F::AlbumArtist));
        }
        blobs.entry(t.blob_id.to_string()).or_default().push(t);
        if let Some(album) = &t.album {
            album_names.entry(fold(album)).or_default().push(t);
        }
        let group = t.album_id.0.clone();
        for (name, absent) in [
            ("Album", t.album.is_none()),
            ("Year", t.year.is_none()),
            ("Track number", t.track_number.is_none()),
            ("Cover", t.cover_art.is_none()),
        ] {
            if absent {
                missing
                    .entry((group.clone(), name.into()))
                    .or_default()
                    .push(t);
            }
        }
        duplicates
            .entry((fold(&t.artist), fold(&t.title)))
            .or_default()
            .push(t);
    }
    for (name, credits) in artist_sorts {
        let Some(sort_name) = tape_person_name::suggest_sort_name(name) else {
            continue;
        };
        let mut changes = Vec::with_capacity(credits.len() * 2);
        let mut affected = BTreeSet::new();
        for (track, credit_field) in credits {
            affected.insert(track.id.clone());
            let sort = match credit_field {
                F::Artist => V::ArtistSortName(sort_name.clone()),
                _ => V::AlbumArtistSortName(sort_name.clone()),
            };
            changes.push(TrackEdit {
                track: track.id.clone(),
                field: sort.field(),
                before: None,
                after: Some(sort),
            });
            // The suggestion also depends on the credit keeping its scanned name.
            let credit = track.field(credit_field);
            changes.push(TrackEdit {
                track: track.id.clone(),
                field: credit_field,
                before: credit.clone(),
                after: credit,
            });
        }
        report.findings.push(Finding {
            key: format!("artist-sort:{name}"),
            kind: FindingKind::ArtistNames,
            tracks: affected.into_iter().collect(),
            subject: name.into(),
            reason: "The first word may be a forename".into(),
            changes,
            exact: false,
        });
    }
    for album in albums.into_values() {
        titles::check_album(&album, &mut report.findings);
    }
    for ((group, field), ts) in missing {
        let first = ts[0];
        report.findings.push(Finding {
            key: format!("missing:{group}:{field}"),
            kind: match field.as_str() {
                "Cover" => FindingKind::MissingCover,
                "Year" => FindingKind::MissingYear,
                "Track number" => FindingKind::MissingTrackNumber,
                _ => FindingKind::MissingInfo,
            },
            tracks: ts.iter().map(|t| t.id.clone()).collect(),
            subject: first.album.clone().unwrap_or_else(|| first.artist.clone()),
            reason: format!("{} track(s) without {}", ts.len(), field.to_lowercase()),
            changes: Vec::new(),
            exact: false,
        });
    }
    for (blob, ts) in blobs {
        if ts.len() > 1 {
            report.findings.push(Finding {
                key: format!("exact:{blob}"),
                kind: FindingKind::Duplicates,
                tracks: ts.iter().map(|t| t.id.clone()).collect(),
                subject: format!("{} · {}", ts[0].title, ts[0].artist),
                reason: "Same normalized audio file, possibly with different metadata".into(),
                changes: Vec::new(),
                exact: true,
            });
        }
    }
    for (name, ts) in album_names {
        let credits: BTreeSet<_> = ts
            .iter()
            .map(|t| t.album_artist.as_deref().unwrap_or(&t.artist))
            .collect();
        // A compilation without an album artist is split into one album per
        // artist; its tracks still fill distinct positions of one year. Two
        // albums that only share a name ("Greatest Hits") both have a track 1,
        // or different years.
        let mut positions = BTreeSet::new();
        let distinct_positions = ts.iter().all(|t| {
            t.track_number
                .is_none_or(|n| positions.insert((t.disc_number.unwrap_or(1), n)))
        });
        let years: BTreeSet<_> = ts.iter().filter_map(|t| t.year).collect();
        if credits.len() > 1 && distinct_positions && years.len() <= 1 {
            report.findings.push(Finding {
                key: format!("credits:{name}"),
                kind: FindingKind::CheckInfo,
                tracks: ts.iter().map(|t| t.id.clone()).collect(),
                subject: ts[0].album.clone().unwrap_or_default(),
                reason: "Same album split across album credits; set one album artist if this \
                         is a compilation"
                    .into(),
                changes: Vec::new(),
                exact: false,
            });
        }
    }
    for (_, mut ts) in duplicates {
        ts.sort_by_key(|t| (t.duration_seconds, t.id.clone()));
        // Duration windows are anchored, not transitively chained: 100/102/104
        // must not become one group whose endpoints differ by four seconds.
        let mut start = 0;
        while start < ts.len() {
            let mut end = start + 1;
            while end < ts.len()
                && match (ts[start].duration_seconds, ts[end].duration_seconds) {
                    (Some(a), Some(b)) => a.abs_diff(b) <= 2,
                    _ => ts[start].blob_id == ts[end].blob_id,
                }
            {
                end += 1;
            }
            let group = &ts[start..end];
            // A group of one file is already an exact finding above.
            if group.len() > 1 && !group.iter().all(|t| t.blob_id == group[0].blob_id) {
                report.findings.push(Finding {
                    key: format!("duplicates:{}", group[0].id.0),
                    kind: FindingKind::Duplicates,
                    tracks: group.iter().map(|t| t.id.clone()).collect(),
                    subject: format!("{} · {}", group[0].title, group[0].artist),
                    reason: "Similar title, artist and duration; compare versions before deciding"
                        .into(),
                    changes: Vec::new(),
                    exact: false,
                });
            }
            start = end;
        }
    }
    report
}
fn fold(s: &str) -> String {
    s.split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase()
}

#[cfg(test)]
mod tests;
