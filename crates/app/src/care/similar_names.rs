//! Artist or album names written slightly differently: case, accents, "&" or
//! "and", punctuation, "Last, First" order.
use super::text::{inverted, name_key};
use super::{F, Finding, FindingKind, Fix, FixInput, Track, V, edit};
use std::cmp::Reverse;
use std::collections::{BTreeMap, BTreeSet};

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
        let credits = [
            (F::Artist, Some(&track.artist)),
            (F::AlbumArtist, track.album_artist.as_ref()),
        ];
        for (field, name) in credits {
            if let Some(name) = name {
                artists
                    .entry(name_key(name))
                    .or_default()
                    .push(Use { track, field, name });
            }
        }
        if let Some(name) = &track.album {
            let owner = track.album_artist.as_deref().unwrap_or(&track.artist);
            albums
                .entry((name_key(owner), name_key(name)))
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
    let mut edits = Vec::new();
    let mut changes = Vec::new();
    for u in uses {
        // The value is the typed one; tracks that already have it are left out.
        edits.push(edit(u.track, u.field, named(u.field, target)));
        // A "Last, First" spelling of a "First Last" name is already a sort
        // name; "Tyler, the Creator" for "Tyler, The Creator" is not.
        if u.field != F::Album && inverted(u.name).is_some() && inverted(target).is_none() {
            let sort = match u.field {
                F::Artist => F::ArtistSortName,
                _ => F::AlbumArtistSortName,
            };
            let empty = match sort {
                F::ArtistSortName => u.track.artist_sort_name.is_none(),
                _ => u.track.album_artist_sort_name.is_none(),
            };
            if empty {
                changes.push(edit(u.track, sort, named(sort, u.name)));
            }
        }
    }
    let inverted_names: Vec<_> = ranked
        .iter()
        .map(|&(name, _)| name)
        .filter(|name| inverted(name).is_some() && inverted(target).is_none())
        .collect();
    let kept = (!changes.is_empty()).then(|| {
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
            }),
        }),
        exact: false,
    });
}

/// `name` as the value of `field`.
fn named(field: F, name: &str) -> V {
    let name = name.to_owned();
    match field {
        F::Artist => V::Artist(name),
        F::AlbumArtist => V::AlbumArtist(Some(name)),
        F::ArtistSortName => V::ArtistSortName(Some(name)),
        F::AlbumArtistSortName => V::AlbumArtistSortName(Some(name)),
        _ => V::Album(Some(name)),
    }
}
