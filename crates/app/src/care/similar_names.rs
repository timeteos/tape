//! Artist or album names written slightly differently: case, accents, "&" or
//! "and", punctuation, "Last, First" order.
use super::text::{inverted, name_key};
use super::{F, Finding, FindingKind, Fix, FixInput, Track, V, edit, tracks_text};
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

/// One finding per spelling that differs from the group's first (the one to
/// keep); `key` is the group's, `what` the kind of name ("artist", "album").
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
    // "Last, First" is a sort name: kept only when nothing else is.
    ranked.sort_by_key(|&(name, count)| (inverted(name).is_some(), Reverse(count), name));
    let target = ranked[0].0;
    let mut suggestions: Vec<_> = ranked.iter().map(|&(n, c)| (n.to_owned(), c)).collect();
    suggestions.sort_by_key(|&(_, count)| Reverse(count));
    for &(spelling, count) in &ranked[1..] {
        let own: Vec<_> = uses.iter().filter(|u| u.name == spelling).collect();
        let mut edits = Vec::new();
        let mut changes = Vec::new();
        for u in &own {
            edits.push(edit(u.track, u.field, Some(named(u.field, target))));
            // A "Last, First" spelling of a "First Last" target is already a sort
            // name; "Tyler, the Creator" for "Tyler, The Creator" is not.
            if u.field != F::Album && inverted(spelling).is_some() && inverted(target).is_none() {
                let sort = match u.field {
                    F::Artist => F::ArtistSortName,
                    _ => F::AlbumArtistSortName,
                };
                if u.track.field(sort).is_none() {
                    changes.push(edit(u.track, sort, Some(named(sort, spelling))));
                }
            }
        }
        let kept = (!changes.is_empty()).then(|| format!("“{spelling}” is kept as the sort name."));
        findings.push(Finding {
            key: format!("{key}:{spelling}"),
            kind: FindingKind::SimilarNames,
            tracks: own
                .iter()
                .map(|u| u.track.id.clone())
                .collect::<BTreeSet<_>>()
                .into_iter()
                .collect(),
            subject: spelling.into(),
            reason: format!("another spelling of “{target}”"),
            fix: Some(Fix {
                action: format!("Rename {what} for {}", tracks_text(count)),
                changes,
                input: Some(FixInput {
                    label: label.into(),
                    value: target.into(),
                    hint: kept,
                    suggestions: suggestions.clone(),
                    edits,
                }),
            }),
            exact: false,
        });
    }
}

/// `name` as the value of `field`.
fn named(field: F, name: &str) -> V {
    let name = name.to_owned();
    match field {
        F::Artist => V::Artist(name),
        F::AlbumArtist => V::AlbumArtist(name),
        F::ArtistSortName => V::ArtistSortName(name),
        F::AlbumArtistSortName => V::AlbumArtistSortName(name),
        _ => V::Album(name),
    }
}
