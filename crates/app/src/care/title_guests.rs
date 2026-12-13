//! Guests credited in a title, "Song (feat. X)": they belong in the artists.
use super::text::{NAME_SEPARATORS, split_names};
use super::{F, Finding, FindingKind, Fix, Track, V, edit};
use std::collections::BTreeSet;
use tape_core::{TrackArtist, TrackArtists};

const KEYWORDS: [&str; 6] = ["feat.", "feat", "ft.", "ft", "featuring", "with"];

/// `known`: every artist and album artist of the library.
pub(super) fn check(tracks: &[&Track], known: &BTreeSet<&str>) -> Option<Finding> {
    let mut changes = Vec::new();
    let mut titles = Vec::new();
    for track in tracks {
        let Some((title, guest)) = guest(&track.title) else {
            continue;
        };
        // A guest text is a list of names, unless the whole text already is
        // an artist: "Tyler, The Creator".
        let names = if known.contains(guest) {
            vec![guest]
        } else {
            split_names(guest, &NAME_SEPARATORS)
        };
        let mut artists: Vec<TrackArtist> = track.artists.iter().cloned().collect();
        artists.extend(
            names
                .into_iter()
                .filter(|name| !track.artists.contains(name))
                .map(TrackArtist::new),
        );
        // A credit that does not fit stays in the title.
        let Ok(artists) = TrackArtists::new(artists) else {
            continue;
        };
        titles.push(*track);
        changes.push(edit(track, F::Title, V::Title(title)));
        // Even an unchanged list guards against the guest disappearing since the scan.
        changes.push(edit(track, F::Artists, V::Artists(artists)));
    }
    let count = titles.len();
    let first = titles.first()?;
    let more = if count > 1 { " …" } else { "" };
    let album = tracks[0];
    Some(Finding {
        key: format!("title-guests:{}", album.album_id.0),
        kind: FindingKind::TitleGuests,
        tracks: titles.iter().map(|t| t.id.clone()).collect(),
        subject: album
            .album
            .clone()
            .unwrap_or_else(|| album.artists.display()),
        reason: format!(
            "{count} title{} credit{} a guest: \"{}\"{more}",
            if count == 1 { "" } else { "s" },
            if count == 1 { "s" } else { "" },
            first.title,
        ),
        fix: Some(Fix {
            action: format!("Move guests to artists for {}", super::tracks_text(count)),
            changes,
            input: None,
        }),
        exact: false,
    })
}

/// The title without its guest credit, and the credit's text: "(feat. X)",
/// "[ft. X]", "(with X)" or a trailing " feat. X".
fn guest(title: &str) -> Option<(String, &str)> {
    let title = title.trim();
    for (open, close) in [('(', ')'), ('[', ']')] {
        let Some(inner) = title.strip_suffix(close) else {
            continue;
        };
        let start = inner.rfind(open)?;
        let (keyword, guest) = inner[start + 1..].split_once(char::is_whitespace)?;
        let head = title[..start].trim_end();
        let guest = guest.trim();
        return (KEYWORDS.contains(&keyword.to_lowercase().as_str())
            && !guest.is_empty()
            && !head.is_empty())
        .then(|| (head.to_owned(), guest));
    }
    let lower = title.to_ascii_lowercase();
    let (start, keyword) = [" feat. ", " ft. ", " featuring "]
        .into_iter()
        .filter_map(|keyword| Some((lower.find(keyword)?, keyword)))
        .min()?;
    let head = title[..start].trim_end();
    let guest = title[start + keyword.len()..].trim();
    (!head.is_empty() && !guest.is_empty() && !guest.contains(['(', '[']))
        .then(|| (head.to_owned(), guest))
}
