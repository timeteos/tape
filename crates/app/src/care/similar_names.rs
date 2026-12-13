//! Artist or album names written slightly differently: case, accents, "&" or
//! "and", punctuation, "Last, First" order.
use super::text::{inverted, name_key};
use super::{F, Finding, FindingKind, Fix, FixInput, Track, TrackEdit, V, edit};
use crate::ArtistText;
use std::cmp::Reverse;
use std::collections::{BTreeMap, BTreeSet};
use tape_core::TrackId;

/// One credit or album name of one track.
struct Use<'a> {
    track: &'a Track,
    field: F,
    name: &'a str,
}

pub(super) fn check(tracks: &[Track], findings: &mut Vec<Finding>) {
    let mut artists: BTreeMap<String, Vec<Use>> = BTreeMap::new();
    let mut albums: BTreeMap<(String, String), Vec<Use>> = BTreeMap::new();
    for track in tracks {
        let credits = track.artists.names().map(|name| (F::Artists, name)).chain(
            track
                .album_artist
                .as_deref()
                .map(|name| (F::AlbumArtist, name)),
        );
        for (field, name) in credits {
            artists
                .entry(name_key(name))
                .or_default()
                .push(Use { track, field, name });
        }
        if let Some(name) = &track.album {
            albums
                .entry((name_key(track.album_credit()), name_key(name)))
                .or_default()
                .push(Use {
                    track,
                    field: F::Album,
                    name,
                });
        }
    }
    for (key, uses) in artists.into_iter().filter(|(key, _)| !key.is_empty()) {
        group(&format!("similar-artist:{key}"), "artist", &uses, findings);
    }
    for ((artist, album), uses) in albums
        .into_iter()
        .filter(|((artist, album), _)| !artist.is_empty() && !album.is_empty())
    {
        let key = format!("similar-album:{artist}:{album}");
        group(&key, "album", &uses, findings);
    }
}

/// One finding per group of spellings: the user picks one (or types another)
/// and every use is renamed to it. `key` is the group's, `what` the kind of
/// name ("artist", "album").
fn group(key: &str, what: &str, uses: &[Use], findings: &mut Vec<Finding>) {
    let label = if what == "artist" {
        "Artist name"
    } else {
        "Album name"
    };
    let mut spellings: BTreeMap<&str, BTreeSet<_>> = BTreeMap::new();
    for u in uses {
        spellings.entry(u.name).or_default().insert(&u.track.id);
    }
    if spellings.len() < 2 {
        return;
    }
    let mut ranked: Vec<_> = spellings
        .iter()
        .map(|(name, ids)| (*name, ids.len()))
        .collect();
    // The suggested choice: "Last, First" is a sort name, chosen only when
    // nothing else is; then the most tracks.
    ranked.sort_by_key(|&(name, count)| (inverted(name).is_some(), Reverse(count), name));
    let target = ranked[0].0;
    let mut edits: Vec<TrackEdit> = Vec::new();
    let mut texts: Vec<Option<ArtistText>> = Vec::new();
    let mut changes = Vec::new();
    // A track's artists are one edit, however many spellings it has.
    let mut artist_edits: BTreeMap<&TrackId, usize> = BTreeMap::new();
    for u in uses {
        // A "Last, First" spelling of a "First Last" name is already a sort
        // name; "Tyler, the Creator" for "Tyler, The Creator" is not.
        let keep_sort =
            u.field != F::Album && inverted(u.name).is_some() && inverted(target).is_none();
        if u.field == F::Artists {
            let index = *artist_edits.entry(&u.track.id).or_insert_with(|| {
                edits.push(edit(u.track, u.field, u.track.field(u.field)));
                texts.push(Some(ArtistText::Names(Vec::new())));
                edits.len() - 1
            });
            if let Some(ArtistText::Names(names)) = &mut texts[index] {
                names.push((u.name.to_owned(), keep_sort.then(|| u.name.to_owned())));
            }
            continue;
        }
        // The value is the typed one; tracks that already have it are left out.
        edits.push(edit(u.track, u.field, named(u.field, target)));
        texts.push(None);
        if keep_sort && u.field == F::AlbumArtist && u.track.album_artist_sort_name.is_none() {
            let sort = F::AlbumArtistSortName;
            changes.push(edit(u.track, sort, named(sort, u.name)));
        }
    }
    for (edit, text) in edits.iter_mut().zip(&texts) {
        if let (Some(text), V::Artists(before)) = (text, &edit.before) {
            edit.after = V::Artists(text.apply(before, target));
        }
    }
    let keeps_sort = !changes.is_empty()
        || texts.iter().flatten().any(
            |text| matches!(text, ArtistText::Names(names) if names.iter().any(|(_, keep)| keep.is_some())),
        );
    let inverted_names: Vec<_> = ranked
        .iter()
        .map(|&(name, _)| name)
        .filter(|name| inverted(name).is_some() && inverted(target).is_none())
        .collect();
    let kept = keeps_sort.then(|| {
        format!(
            "“{}” is kept as the sort name.",
            inverted_names.join("”, “")
        )
    });
    let mut choices: Vec<_> = ranked.iter().map(|&(n, c)| (n.to_owned(), c)).collect();
    choices.sort_by_key(|&(_, count)| Reverse(count));
    findings.push(Finding {
        key: key.to_owned(),
        kind: FindingKind::SimilarNames,
        tracks: spellings
            .values()
            .flatten()
            .map(|&id| id.clone())
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect(),
        subject: choices
            .iter()
            .map(|(name, _)| name.as_str())
            .collect::<Vec<_>>()
            .join(" / "),
        reason: format!("One {what} spelled {} ways", choices.len()),
        fix: Some(Fix {
            action: format!("Rename {what}"),
            changes,
            input: Some(FixInput {
                label: label.into(),
                value: target.into(),
                hint: kept,
                suggestions: choices,
                edits,
                artist_texts: texts,
            }),
        }),
        exact: false,
    });
}

/// `name` as the value of `field`.
fn named(field: F, name: &str) -> V {
    let name = name.to_owned();
    match field {
        F::AlbumArtist => V::AlbumArtist(Some(name)),
        F::AlbumArtistSortName => V::AlbumArtistSortName(Some(name)),
        _ => V::Album(Some(name)),
    }
}
