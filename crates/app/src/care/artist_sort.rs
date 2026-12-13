//! Credits whose sort name is missing and can be suggested from the name.
use super::{F, Finding, FindingKind, Fix, FixInput, Track, V, edit};
use crate::ArtistText;
use std::collections::{BTreeMap, BTreeSet};

pub(super) fn check(tracks: &[Track], findings: &mut Vec<Finding>) {
    let mut credits: BTreeMap<&str, Vec<(&Track, F)>> = BTreeMap::new();
    for t in tracks {
        for artist in t.artists.iter().filter(|artist| artist.sort_name.is_none()) {
            credits
                .entry(&artist.name)
                .or_default()
                .push((t, F::Artists));
        }
        if t.album_artist_sort_name.is_none()
            && let Some(name) = t.album_artist.as_deref()
        {
            credits.entry(name).or_default().push((t, F::AlbumArtist));
        }
    }
    for (name, credits) in credits {
        let Some(sort_name) = tape_person_name::suggest_sort_name(name) else {
            continue;
        };
        let mut guards = Vec::new();
        let mut edits = Vec::with_capacity(credits.len());
        let mut texts = Vec::with_capacity(credits.len());
        let mut affected = BTreeSet::new();
        for (track, credit_field) in credits {
            affected.insert(track.id.clone());
            // The list is one value: its own `before` guards the name too.
            let (sort, text) = match credit_field {
                F::Artists => {
                    let mut artists = track.artists.clone();
                    artists.set_sort_name(name, Some(sort_name.clone()));
                    (V::Artists(artists), Some(ArtistText::SortName(name.into())))
                }
                _ => {
                    // The suggestion also depends on the credit keeping its scanned name.
                    guards.push(edit(track, credit_field, track.field(credit_field)));
                    (V::AlbumArtistSortName(Some(sort_name.clone())), None)
                }
            };
            edits.push(edit(track, sort.field(), sort));
            texts.push(text);
        }
        findings.push(Finding {
            key: format!("artist-sort:{name}"),
            kind: FindingKind::ArtistSort,
            tracks: affected.into_iter().collect(),
            subject: name.into(),
            reason: "The first word may be a forename".into(),
            fix: Some(Fix {
                action: "Set sort name".into(),
                changes: guards,
                input: Some(FixInput {
                    label: "Sort name".into(),
                    value: sort_name,
                    hint: Some(format!(
                        "Only changes the A–Z order; the name shown stays “{name}”."
                    )),
                    suggestions: Vec::new(),
                    edits,
                    artist_texts: texts,
                }),
            }),
            exact: false,
        });
    }
}
