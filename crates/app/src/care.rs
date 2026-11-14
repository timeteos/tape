//! Read-only, deterministic library checks. No network calls and no mutations.
use crate::{CareReport, Finding, FindingKind, TrackEdit, TrackField as F, TrackValue as V};
use std::collections::{BTreeMap, BTreeSet};
use tape_catalog::Track;

pub(crate) fn scan(tracks: &[Track]) -> CareReport {
    let mut report = CareReport {
        scanned: tracks.len(),
        findings: Vec::new(),
    };
    let mut missing: BTreeMap<(String, String), Vec<&Track>> = BTreeMap::new();
    let mut blobs: BTreeMap<String, Vec<&Track>> = BTreeMap::new();
    let mut album_names: BTreeMap<String, Vec<&Track>> = BTreeMap::new();
    let mut duplicates: BTreeMap<(String, String), Vec<&Track>> = BTreeMap::new();
    for t in tracks {
        blobs.entry(t.blob_id.to_string()).or_default().push(t);
        if let Some(album) = &t.album {
            album_names.entry(fold(album)).or_default().push(t);
        }
        let group = t
            .album_id
            .as_ref()
            .map(|id| id.0.clone())
            .unwrap_or_else(|| format!("artist:{}", t.artist));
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
        let mut title = t.title.as_str();
        let mut reason = Vec::new();
        for sep in [" - ", " – ", " — "] {
            if let Some((prefix, rest)) = title.split_once(sep)
                && fold(prefix) == fold(&t.artist)
                && !rest.trim().is_empty()
            {
                title = rest.trim();
                reason.push("Title starts with the artist name");
                break;
            }
        }
        let mut number = None;
        let digits = title.bytes().take_while(u8::is_ascii_digit).count();
        if (1..=2).contains(&digits) {
            let rest = &title[digits..];
            let stripped = rest
                .strip_prefix(" - ")
                .or_else(|| rest.strip_prefix(". "))
                .or_else(|| rest.strip_prefix(' '));
            if let (Ok(n), Some(rest)) = (title[..digits].parse::<u32>(), stripped)
                && n > 0
                && !rest.trim().is_empty()
                && t.track_number.is_none_or(|old| old == n)
            {
                number = Some(n);
                title = rest.trim();
                reason.push("Title starts with a track number");
            }
        }
        if title != t.title {
            let mut changes = vec![TrackEdit {
                track: t.id.clone(),
                field: F::Title,
                before: Some(V::Title(t.title.clone())),
                after: Some(V::Title(title.into())),
            }];
            if let Some(n) = number
                && t.track_number != Some(n)
            {
                changes.push(TrackEdit {
                    track: t.id.clone(),
                    field: F::TrackNumber,
                    before: t.field(F::TrackNumber),
                    after: Some(V::TrackNumber(n)),
                });
            }
            report.findings.push(Finding {
                key: format!("title:{}", t.id.0),
                kind: FindingKind::CheckInfo,
                tracks: vec![t.id.clone()],
                subject: t.title.clone(),
                reason: reason.join("; "),
                changes,
                exact: false,
            });
        }
    }
    for ((group, field), ts) in missing {
        let first = ts[0];
        report.findings.push(Finding {
            key: format!("missing:{group}:{field}"),
            kind: if field == "Cover" {
                FindingKind::MissingCover
            } else {
                FindingKind::MissingInfo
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
