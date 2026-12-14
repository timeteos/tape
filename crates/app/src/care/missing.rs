//! Albums with tracks that lack an album name, year, track number or cover.
use super::{F, Finding, FindingKind, Fix, FixInput, Track, edit};
use std::collections::BTreeMap;

pub(super) fn check(albums: &BTreeMap<&str, Vec<&Track>>, findings: &mut Vec<Finding>) {
    type Absent = fn(&Track) -> bool;
    /// What the card asks for, when the user can type it: the field and its labels.
    type Input = Option<(F, &'static str, &'static str)>;
    const FIELDS: [(&str, FindingKind, Absent, Input); 4] = [
        (
            "Album",
            FindingKind::MissingInfo,
            |t| t.album.is_none(),
            Some((F::Album, "Album name", "album")),
        ),
        (
            "Year",
            FindingKind::MissingYear,
            |t| t.year.is_none(),
            Some((F::Year, "Year", "year")),
        ),
        (
            "Track number",
            FindingKind::MissingTrackNumber,
            |t| t.track_number.is_none(),
            None,
        ),
        (
            "Cover",
            FindingKind::MissingCover,
            |t| t.cover_art.is_none(),
            None,
        ),
    ];
    for (id, album) in albums {
        for (name, kind, absent, input) in FIELDS {
            let missing: Vec<_> = album.iter().filter(|t| absent(t)).collect();
            let Some(first) = missing.first() else {
                continue;
            };
            let fix = input.map(|(field, label, what)| Fix {
                action: format!("Set {what}"),
                changes: Vec::new(),
                input: Some(FixInput {
                    label: label.into(),
                    value: String::new(),
                    hint: None,
                    suggestions: Vec::new(),
                    edits: missing
                        .iter()
                        .map(|t| edit(t, field, t.field(field)))
                        .collect(),
                    artist_texts: Vec::new(),
                }),
            });
            findings.push(Finding {
                key: format!("missing:{id}:{name}"),
                kind,
                tracks: missing.iter().map(|t| t.id.clone()).collect(),
                subject: first
                    .album
                    .clone()
                    .unwrap_or_else(|| first.artists.display()),
                reason: format!("{} track(s) without {}", missing.len(), name.to_lowercase()),
                fix,
                exact: false,
            });
        }
    }
}
