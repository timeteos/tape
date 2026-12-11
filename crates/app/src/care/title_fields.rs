//! Titles that also hold other fields, joined with " - " the same way on
//! every track: `01 - U2 - Song`, `Artist - CD01 - Album - 02 - Song`.
use super::text::{is_version_label, name_key};
use super::{Finding, FindingKind, Fix, Track, TrackEdit, V, tracks_text};
use std::collections::{BTreeMap, BTreeSet};

#[derive(PartialEq)]
enum Role {
    Credit,
    Disc,
    Number,
    Text,
}

pub(super) fn check(tracks: &[&Track]) -> Option<Finding> {
    if tracks.len() < 2 {
        return None;
    }
    let rows: Vec<Vec<String>> = tracks
        .iter()
        .map(|t| segments(&t.title))
        .collect::<Option<_>>()?;
    let width = rows[0].len();
    if width < 2 || rows.iter().any(|row| row.len() != width) {
        return None;
    }
    let column = |p: usize| rows.iter().map(move |row| row[p].as_str());
    let role = |p: usize| {
        let credit = tracks.iter().zip(column(p)).all(|(t, segment)| {
            let key = name_key(segment);
            [Some(&t.artist), t.album_artist.as_ref(), t.album.as_ref()]
                .into_iter()
                .flatten()
                .any(|name| name_key(name) == key)
        });
        if credit {
            Role::Credit
        } else if column(p).all(|s| disc(s).is_some()) {
            Role::Disc
        } else if column(p).all(|s| number(s).is_some()) {
            Role::Number
        } else {
            Role::Text
        }
    };
    let roles: Vec<_> = (0..width).map(role).collect();
    let position = |wanted: Role| roles.iter().position(|r| *r == wanted);
    let numbers = roles.iter().filter(|r| **r == Role::Number).count();
    let texts: Vec<_> = (0..width).filter(|&p| roles[p] == Role::Text).collect();
    // Without a credit, disc or number there is no evidence of a file-name pattern.
    if numbers > 1 || texts.is_empty() || texts.len() == width {
        return None;
    }
    let distinct = |p: usize| column(p).collect::<BTreeSet<_>>().len();
    let (title_column, album_column) = match texts[..] {
        [title] => (title, None),
        [a, b] if tracks.iter().all(|t| t.album.is_none()) && distinct(a) != distinct(b) => {
            if distinct(a) < distinct(b) {
                (b, Some(a))
            } else {
                (a, Some(b))
            }
        }
        _ => return None,
    };
    // "Song - Radio Edit" is a version, not a title behind a credit.
    if column(title_column).any(is_version_label) {
        return None;
    }
    let number_column = position(Role::Number);
    let disc_column = position(Role::Disc);
    let parsed = |p: Option<usize>, i: usize, parse: fn(&str) -> Option<u32>| {
        p.and_then(|p| parse(&rows[i][p]))
    };
    // Never override a position the track already has.
    for (i, t) in tracks.iter().enumerate() {
        let differs =
            |old: Option<u32>, new: Option<u32>| old.is_some() && new.is_some() && old != new;
        if differs(t.track_number, parsed(number_column, i, number))
            || differs(t.disc_number, parsed(disc_column, i, disc))
        {
            return None;
        }
    }
    // Each original album on one disc: the disc number says nothing more.
    let mut discs_per_album: BTreeMap<&str, BTreeSet<u32>> = BTreeMap::new();
    if let (Some(album), Some(_)) = (album_column, disc_column) {
        for (i, row) in rows.iter().enumerate() {
            discs_per_album
                .entry(&row[album])
                .or_default()
                .extend(parsed(disc_column, i, disc));
        }
    }
    let write_disc = disc_column.is_some()
        && (album_column.is_none() || discs_per_album.values().any(|d| d.len() != 1));

    let mut changes = Vec::new();
    for (i, t) in tracks.iter().enumerate() {
        let mut edit = |after: V| {
            changes.push(TrackEdit {
                track: t.id.clone(),
                field: after.field(),
                before: t.field(after.field()),
                after,
            });
        };
        edit(V::Title(rows[i][title_column].clone()));
        if let Some(album) = album_column {
            edit(V::Album(Some(rows[i][album].clone())));
        }
        if t.track_number.is_none()
            && let Some(n) = parsed(number_column, i, number)
        {
            edit(V::TrackNumber(Some(n)));
        }
        if write_disc
            && t.disc_number.is_none()
            && let Some(n) = parsed(disc_column, i, disc)
        {
            edit(V::DiscNumber(Some(n)));
        }
    }
    let mut holds = Vec::new();
    if roles.contains(&Role::Credit) {
        holds.push("a credit");
    }
    if album_column.is_some() {
        holds.push("the album");
    }
    if disc_column.is_some() {
        holds.push("the disc");
    }
    if number_column.is_some() {
        holds.push("the track number");
    }
    let first = tracks[0];
    Some(Finding {
        key: format!("title-fields:{}", first.album_id.0),
        kind: FindingKind::TitleFields,
        tracks: tracks.iter().map(|t| t.id.clone()).collect(),
        subject: first.album.clone().unwrap_or_else(|| first.artist.clone()),
        reason: format!("{} titles also hold {}", tracks.len(), holds.join(", ")),
        fix: Some(Fix {
            action: format!("Fill fields for {}", tracks_text(tracks.len())),
            changes,
            input: None,
        }),
        exact: false,
    })
}

/// The non-empty parts of a title around " - ", " – " and " — ".
fn segments(title: &str) -> Option<Vec<String>> {
    title
        .replace(" – ", " - ")
        .replace(" — ", " - ")
        .split(" - ")
        .map(|s| Some(s.trim()).filter(|s| !s.is_empty()).map(String::from))
        .collect()
}

fn number(s: &str) -> Option<u32> {
    (s.len() <= 3 && s.bytes().all(|b| b.is_ascii_digit()))
        .then(|| s.parse().ok().filter(|&n| n > 0))?
}

/// `CD01`, `Disc 2`, `disk3`.
fn disc(s: &str) -> Option<u32> {
    let lower = s.to_lowercase();
    let rest = ["disc", "disk", "cd"]
        .iter()
        .find_map(|prefix| lower.strip_prefix(prefix))?;
    let digits = rest.trim_start();
    (matches!(digits.len(), 1 | 2) && digits.bytes().all(|b| b.is_ascii_digit()))
        .then(|| digits.parse().ok().filter(|&n| n > 0))?
}
