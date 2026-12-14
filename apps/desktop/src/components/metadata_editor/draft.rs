//! The editor's logic, without GPUI: what each field holds now, what its
//! text means (Keep, Set or Clear) and the edits a save writes.

use std::collections::HashSet;

use tape_app::{TrackDetails, TrackEdit, TrackField, TrackValue};
use tape_core::ops::{
    InvalidTrackArtists, MAX_TEXT_BYTES, MAX_TRACK_ARTISTS, TrackArtist, TrackArtists,
};

/// The text fields, in the form's Tab order. The artists are text only when
/// renaming an artist; otherwise they have rows.
pub(crate) const TEXT_FIELDS: [TrackField; 8] = [
    TrackField::Title,
    TrackField::Artists,
    TrackField::AlbumArtist,
    TrackField::AlbumArtistSortName,
    TrackField::Album,
    TrackField::TrackNumber,
    TrackField::DiscNumber,
    TrackField::Year,
];

pub(crate) fn label(field: TrackField) -> &'static str {
    match field {
        TrackField::Title => "Title",
        TrackField::Artists => "Artists",
        TrackField::Album => "Album",
        TrackField::AlbumArtist => "Album artist",
        TrackField::AlbumArtistSortName => "Album artist sort name",
        TrackField::TrackNumber => "Track",
        TrackField::DiscNumber => "Disc",
        TrackField::Year => "Year",
        TrackField::Cover => "Cover",
        TrackField::Loudness => "Loudness",
        TrackField::Elo => "Elo rating",
    }
}

/// The empty value of an optional field; `None` for the required title.
pub(crate) fn empty_value(field: TrackField) -> Option<TrackValue> {
    match field {
        TrackField::Title => None,
        TrackField::Artists => Some(TrackValue::Artists(TrackArtists::default())),
        TrackField::Album => Some(TrackValue::Album(None)),
        TrackField::AlbumArtist => Some(TrackValue::AlbumArtist(None)),
        TrackField::AlbumArtistSortName => Some(TrackValue::AlbumArtistSortName(None)),
        TrackField::TrackNumber => Some(TrackValue::TrackNumber(None)),
        TrackField::DiscNumber => Some(TrackValue::DiscNumber(None)),
        TrackField::Year => Some(TrackValue::Year(None)),
        TrackField::Cover => Some(TrackValue::Cover(None)),
        TrackField::Loudness => Some(TrackValue::Loudness(None)),
        TrackField::Elo => Some(TrackValue::Elo(None)),
    }
}

/// A value as the form shows it; empty fields and covers show nothing.
pub(crate) fn display(value: &TrackValue) -> Option<String> {
    match value {
        TrackValue::Title(text) => Some(text.clone()),
        TrackValue::Artists(artists) => (!artists.is_empty()).then(|| {
            artists
                .iter()
                .map(|artist| match &artist.sort_name {
                    Some(sort_name) => format!("{} | {sort_name}", artist.name),
                    None => artist.name.clone(),
                })
                .collect::<Vec<_>>()
                .join("; ")
        }),
        TrackValue::Album(text)
        | TrackValue::AlbumArtist(text)
        | TrackValue::AlbumArtistSortName(text) => text.clone(),
        TrackValue::TrackNumber(number)
        | TrackValue::DiscNumber(number)
        | TrackValue::Year(number) => number.map(|n| n.to_string()),
        TrackValue::Cover(_) => None,
        // Never listed: the app's measure and the duels' outcome, not
        // fields to edit.
        TrackValue::Loudness(loudness) => loudness.map(|l| format!("{:.1} LUFS", l.lufs())),
        TrackValue::Elo(elo) => elo.map(|elo| elo.rating.to_string()),
    }
}

/// The field's distinct values on these tracks, most frequent first, with
/// their counts. One entry: every track has the same.
pub(crate) fn distinct(
    details: &[TrackDetails],
    field: TrackField,
) -> Vec<(Option<String>, usize)> {
    let mut values: Vec<(Option<String>, usize)> = Vec::new();
    for details in details {
        let value = display(&details.track.field(field));
        match values.iter_mut().find(|(known, _)| *known == value) {
            Some((_, count)) => *count += 1,
            None => values.push((value, 1)),
        }
    }
    // Stable: equal counts keep the tracks' order.
    values.sort_by_key(|(_, count)| std::cmp::Reverse(*count));
    values
}

/// The text a field starts with, and its placeholder.
pub(crate) fn initial_text(current: &[(Option<String>, usize)], tracks: usize) -> (String, String) {
    match current {
        [(value, _)] => (value.clone().unwrap_or_default(), String::new()),
        values => (
            String::new(),
            format!("Mixed · {} values on {tracks} tracks", values.len()),
        ),
    }
}

/// Whether the user edited a field: its text means a Set or a Clear, or is
/// not valid yet. When the tracks are read again after a conflict, only
/// these fields keep their text; any other shows the new values, so that
/// saving again cannot write back the values first loaded over another
/// device's edit.
pub(crate) fn is_edited(
    field: TrackField,
    current: &[(Option<String>, usize)],
    text: &str,
    cleared: bool,
) -> bool {
    change(field, current, text, cleared) != Ok(Change::Keep)
}

/// Whether a new cover goes only to the tracks without one: a choice only
/// when some tracks have a cover and some do not. `choice`: the user's,
/// kept when the tracks are read again; by default, yes for mixed covers.
pub(crate) fn only_missing(with_cover: usize, tracks: usize, choice: Option<bool>) -> bool {
    choice.unwrap_or(with_cover > 0 && with_cover < tracks)
}

/// What a cover draft asks for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum CoverKind {
    Keep,
    /// A new image.
    Set,
    Clear,
}

/// The discs of an album to give covers to, in order (no disc number
/// first); none unless the tracks are on at least two.
pub(crate) fn discs(numbers: impl IntoIterator<Item = Option<u32>>) -> Vec<Option<u32>> {
    let mut discs: Vec<Option<u32>> = Vec::new();
    for number in numbers {
        if !discs.contains(&number) {
            discs.push(number);
        }
    }
    discs.sort();
    if discs.len() < 2 { Vec::new() } else { discs }
}

/// A disc as the form names it.
pub(crate) fn disc_label(disc: Option<u32>) -> String {
    match disc {
        Some(number) => format!("Disc {number}"),
        None => "No disc number".to_owned(),
    }
}

/// The tracks each cover draft that is not Keep applies to, as indexes in
/// `tracks` (each one's disc number and whether it has a cover): `None` is
/// the album-wide draft, `Some(index)` the draft of `discs[index]`. A
/// disc's draft, when not Keep, overrides the album-wide one for its
/// tracks; the album-wide draft goes to the other tracks, a new image only
/// to those without a cover when `only_missing`. A draft without tracks is
/// left out.
pub(crate) fn cover_assignments(
    tracks: &[(Option<u32>, bool)],
    album: CoverKind,
    discs: &[(Option<u32>, CoverKind)],
    only_missing: bool,
) -> Vec<(Option<usize>, Vec<usize>)> {
    let overridden = |disc: Option<u32>| {
        discs
            .iter()
            .any(|(number, kind)| *number == disc && *kind != CoverKind::Keep)
    };
    let mut assignments = Vec::new();
    if album != CoverKind::Keep {
        let only_without = album == CoverKind::Set && only_missing;
        let targets: Vec<usize> = (0..tracks.len())
            .filter(|&i| !overridden(tracks[i].0) && !(only_without && tracks[i].1))
            .collect();
        assignments.push((None, targets));
    }
    for (index, (disc, kind)) in discs.iter().enumerate() {
        if *kind != CoverKind::Keep {
            let targets: Vec<usize> = (0..tracks.len())
                .filter(|&i| tracks[i].0 == *disc)
                .collect();
            assignments.push((Some(index), targets));
        }
    }
    assignments.retain(|(_, targets)| !targets.is_empty());
    assignments
}

/// What saving does to a field.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Change {
    Keep,
    Set(TrackValue),
    Clear,
}

/// The value typed for `field`, trimmed: a required field must not be
/// empty, a number is a whole number above 0, text fits an operation.
pub(crate) fn parse(field: TrackField, text: &str) -> Result<TrackValue, &'static str> {
    let text = text.trim();
    let number = || match text.parse::<u32>() {
        Ok(number) if number > 0 => Ok(number),
        _ => Err("A whole number above 0"),
    };
    if text.len() > MAX_TEXT_BYTES {
        return Err("Too long");
    }
    if text.is_empty() {
        return match field {
            TrackField::Title => Err("Required"),
            TrackField::Cover | TrackField::Loudness | TrackField::Elo => Err("Not a text field"),
            _ => Ok(empty_value(field).expect("optional field has empty value")),
        };
    }
    match field {
        TrackField::Title => Ok(TrackValue::Title(text.to_owned())),
        TrackField::Album => Ok(TrackValue::Album(Some(text.to_owned()))),
        TrackField::AlbumArtist => Ok(TrackValue::AlbumArtist(Some(text.to_owned()))),
        TrackField::AlbumArtistSortName => {
            Ok(TrackValue::AlbumArtistSortName(Some(text.to_owned())))
        }
        TrackField::TrackNumber => number().map(|n| TrackValue::TrackNumber(Some(n))),
        TrackField::DiscNumber => number().map(|n| TrackValue::DiscNumber(Some(n))),
        TrackField::Year => number().map(|n| TrackValue::Year(Some(n))),
        // The artists have their own rows.
        TrackField::Artists | TrackField::Cover | TrackField::Loudness | TrackField::Elo => {
            Err("Not a text field")
        }
    }
}

/// What the text typed in the form of an artist means when renaming the
/// artist `name`: a plain name, not a list of artists.
pub(crate) fn rename_change(name: &str, text: &str) -> Result<Change, &'static str> {
    let text = text.trim();
    if text.is_empty() {
        Err("Required")
    } else if text.len() > MAX_TEXT_BYTES {
        Err("Too long")
    } else if text == name {
        Ok(Change::Keep)
    } else {
        Ok(Change::Set(TrackValue::Artists(TrackArtists::one(text))))
    }
}

/// What the artists field is doing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ArtistsMode {
    /// Tracks with different lists, left as they are.
    Keep,
    /// The rows are the whole list of every track.
    Set,
    /// The first row is an artist added to the list of each track.
    Add,
}

/// The tracks' lists, counted without repeats.
pub(crate) fn different_lists<'a>(lists: impl IntoIterator<Item = &'a TrackArtists>) -> usize {
    lists.into_iter().collect::<HashSet<_>>().len()
}

/// The list the rows (name, sort name) make: rows without a name are left
/// out, texts are trimmed, an empty sort name is none (ADR 0017).
pub(crate) fn artists_from_rows(rows: &[(&str, &str)]) -> Result<TrackArtists, &'static str> {
    let artists = rows
        .iter()
        .filter(|(name, _)| !name.trim().is_empty())
        .map(|(name, sort_name)| TrackArtist {
            name: name.trim().to_owned(),
            sort_name: Some(sort_name.trim().to_owned()).filter(|sort| !sort.is_empty()),
        })
        .collect();
    TrackArtists::new(artists).map_err(artists_error)
}

fn artists_error(error: InvalidTrackArtists) -> &'static str {
    match error {
        InvalidTrackArtists::TooMany(_) => "At most 8 artists",
        InvalidTrackArtists::DuplicateName(_) => "An artist is listed twice",
        InvalidTrackArtists::TooLarge(_) => "Too long",
        InvalidTrackArtists::BlankName | InvalidTrackArtists::BlankSortName => "A name is empty",
    }
}

/// The list each track has once saved, in the order of `before`, its
/// current lists.
pub(crate) fn artists_after(
    mode: ArtistsMode,
    rows: &[(&str, &str)],
    before: &[&TrackArtists],
) -> Result<Vec<TrackArtists>, String> {
    let keep = || before.iter().map(|list| (*list).clone()).collect();
    match mode {
        ArtistsMode::Keep => Ok(keep()),
        ArtistsMode::Set => Ok(vec![artists_from_rows(rows)?; before.len()]),
        ArtistsMode::Add => {
            let added = artists_from_rows(&rows[..rows.len().min(1)])?;
            let Some(artist) = added.first() else {
                return Ok(keep());
            };
            let mut full = 0;
            let mut after = Vec::with_capacity(before.len());
            for list in before {
                if list.contains(&artist.name) {
                    after.push((*list).clone());
                } else if list.len() >= MAX_TRACK_ARTISTS {
                    full += 1;
                    after.push((*list).clone());
                } else {
                    let mut all = list.as_slice().to_vec();
                    all.push(artist.clone());
                    after.push(TrackArtists::new(all).map_err(artists_error)?);
                }
            }
            match full {
                0 => Ok(after),
                1 => Err("1 track already has 8 artists".to_owned()),
                n => Err(format!("{n} tracks already have 8 artists")),
            }
        }
    }
}

/// The edits that give each track its list in `after` (see
/// [`artists_after`]), those whose list differs.
pub(crate) fn artists_edits(details: &[TrackDetails], after: Vec<TrackArtists>) -> Vec<TrackEdit> {
    details
        .iter()
        .zip(after)
        .filter(|(details, after)| details.track.artists != *after)
        .map(|(details, after)| TrackEdit {
            track: details.track.id.clone(),
            field: TrackField::Artists,
            before: TrackValue::Artists(details.track.artists.clone()),
            after: TrackValue::Artists(after),
        })
        .collect()
}

/// What the text typed in a field means.
///
/// `current`: [`distinct`] of the field. `cleared`: the field's Clear was
/// clicked and nothing typed since.
///
/// One current value: the text starts as it; the same value again is Keep,
/// nothing is Clear. Several (mixed): the text starts empty and empty is
/// Keep, unless cleared.
pub(crate) fn change(
    field: TrackField,
    current: &[(Option<String>, usize)],
    text: &str,
    cleared: bool,
) -> Result<Change, &'static str> {
    let mixed = current.len() > 1;
    if text.trim().is_empty() {
        let all_empty = current.iter().all(|(value, _)| value.is_none());
        if all_empty || (mixed && !cleared) {
            return Ok(Change::Keep);
        }
        return if empty_value(field).is_some() {
            Ok(Change::Clear)
        } else {
            Err("Required")
        };
    }
    // An untouched field keeps its loaded value: it is never parsed again, as
    // an artist named "A|B" would be rewritten.
    if !mixed && current.first().and_then(|(value, _)| value.as_deref()) == Some(text.trim()) {
        return Ok(Change::Keep);
    }
    let value = parse(field, text)?;
    let shown = display(&value);
    if !mixed && current.first().and_then(|(value, _)| value.as_deref()) == shown.as_deref() {
        return Ok(Change::Keep);
    }
    Ok(Change::Set(value))
}

/// The edits that apply `change` to these tracks: one per track whose
/// value differs, with the value loaded as `before`.
pub(crate) fn field_edits<'a>(
    details: impl IntoIterator<Item = &'a TrackDetails>,
    field: TrackField,
    change: &Change,
) -> Vec<TrackEdit> {
    let after = match change {
        Change::Keep => return Vec::new(),
        Change::Set(value) => value.clone(),
        Change::Clear => match empty_value(field) {
            Some(value) => value,
            None => return Vec::new(),
        },
    };
    details
        .into_iter()
        .filter_map(|details| {
            let before = details.track.field(field);
            (before != after).then(|| TrackEdit {
                track: details.track.id.clone(),
                field,
                before,
                after: after.clone(),
            })
        })
        .collect()
}

#[cfg(test)]
mod tests;
