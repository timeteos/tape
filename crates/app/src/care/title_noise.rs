//! Album patterns, track-number affixes and credits inside titles, as one
//! finding per album.
use super::text::{fold, is_version_label, number_affix, remove_matching_phrase};
use super::{F, Finding, FindingKind, Fix, Track, TrackEdit, V};

pub(super) fn check(tracks: &[&Track]) -> Option<Finding> {
    let album = album_prefix(tracks);
    // Both would rewrite the start of every title.
    let shared = album.is_none().then(|| shared_phrase(tracks)).flatten();
    let mut changes = Vec::new();
    let mut reasons: Vec<&str> = Vec::new();
    let mut affected = 0;
    for track in tracks {
        let mut note = |reason| {
            if !reasons.contains(&reason) {
                reasons.push(reason);
            }
        };
        let start = match album.and_then(|album| without_prefix(&track.title, album)) {
            Some(rest) => {
                note("the album name");
                rest
            }
            None => track.title.clone(),
        };
        let mut parsed = number_affix(&start, track.track_number);
        let mut title = parsed
            .as_ref()
            .map_or_else(|| start.clone(), |(title, _)| title.clone());
        if let Some(phrase) = &shared {
            if let Some(cleaned) = remove_matching_phrase(&title, phrase) {
                title = cleaned;
                note("a phrase shared by the album");
            } else if let Some(cleaned) = remove_matching_phrase(&track.title, phrase) {
                // The stripped number was part of the shared phrase.
                title = cleaned;
                parsed = None;
                note("a phrase shared by the album");
            }
        }
        let mut number = parsed.map(|(_, position)| position);
        let before_credits = title.clone();
        for credit in [
            Some(track.artist.as_str()),
            track.album_artist.as_deref(),
            track.album.as_deref(),
        ]
        .into_iter()
        .flatten()
        {
            if let Some(cleaned) = remove_matching_phrase(&title, &fold(credit)) {
                title = cleaned;
            }
        }
        if title != before_credits {
            note("a credit");
        }
        if number.is_none()
            && let Some((cleaned, position)) = number_affix(&title, track.track_number)
        {
            title = cleaned;
            number = Some(position);
        }
        if number.is_some() {
            note("the track number");
        }
        if title == track.title {
            continue;
        }
        affected += 1;
        changes.push(TrackEdit {
            track: track.id.clone(),
            field: F::Title,
            before: track.field(F::Title),
            after: Some(V::Title(title)),
        });
        if let Some(number) = number {
            changes.push(TrackEdit {
                track: track.id.clone(),
                field: F::TrackNumber,
                before: track.field(F::TrackNumber),
                after: Some(V::TrackNumber(number)),
            });
        }
    }
    if changes.is_empty() {
        return None;
    }
    let first = tracks[0];
    Some(Finding {
        key: format!("title-noise:{}", first.album_id.0),
        kind: FindingKind::TitleNoise,
        tracks: tracks.iter().map(|t| t.id.clone()).collect(),
        subject: first.album.clone().unwrap_or_else(|| first.artist.clone()),
        reason: format!("{affected} titles hold {}", reasons.join(", ")),
        fix: Some(Fix {
            action: format!("Clean {affected} titles"),
            changes,
            input: None,
        }),
        exact: false,
    })
}

/// The album's name when every title of the album starts with it
/// (`String Quartet No.3 "Mishima" I. 1957`): the work, repeated per movement.
fn album_prefix<'a>(tracks: &[&'a Track]) -> Option<&'a str> {
    let album = tracks.first()?.album.as_deref()?;
    (tracks.len() >= 2
        && tracks
            .iter()
            .all(|t| without_prefix(&t.title, album).is_some()))
    .then_some(album)
}

/// `title` without `name` at its start, ignoring case, when a word, not a
/// version label ("Song (Live)"), remains after a space or a separator.
fn without_prefix(title: &str, name: &str) -> Option<String> {
    let head = title.get(..name.len())?;
    if head.to_lowercase() != name.to_lowercase() {
        return None;
    }
    let rest = &title[name.len()..];
    if rest.starts_with(char::is_alphanumeric) {
        return None;
    }
    let rest = rest.trim_start_matches(|c: char| {
        c.is_whitespace() || matches!(c, '-' | '–' | '—' | ':' | '|' | '_' | '/' | '•' | ',')
    });
    (rest.chars().any(char::is_alphanumeric) && !is_version_label(rest)).then(|| rest.to_owned())
}

fn word_spans(title: &str) -> Vec<(usize, usize)> {
    let mut spans = Vec::new();
    let mut start = None;
    for (i, c) in title.char_indices() {
        if c.is_alphanumeric() {
            start.get_or_insert(i);
        } else if let Some(start) = start.take() {
            spans.push((start, i));
        }
    }
    if let Some(start) = start {
        spans.push((start, title.len()));
    }
    spans
}

fn shared_phrase(tracks: &[&Track]) -> Option<String> {
    if tracks.len() < 2 || tracks[0].album.is_none() {
        return None;
    }
    let titles: Vec<_> = tracks.iter().map(|track| fold(&track.title)).collect();
    let shortest = titles.iter().min_by_key(|title| title.len())?;
    if titles.iter().all(|title| title == shortest) {
        return None;
    }
    // Prefer a known credit to a coincidental common phrase.
    for credit in [
        tracks[0].album.as_deref(),
        tracks[0].album_artist.as_deref(),
        Some(tracks[0].artist.as_str()),
    ]
    .into_iter()
    .flatten()
    .map(fold)
    {
        if !credit.is_empty()
            && tracks
                .iter()
                .all(|track| remove_matching_phrase(&track.title, &credit).is_some())
        {
            return Some(credit);
        }
    }
    // A shared phrase needs visible separators in every title.
    let spans = word_spans(shortest);
    let mut best = None;
    let mut best_count = 0;
    for (index, &(start, _)) in spans.iter().enumerate() {
        let ends = &spans[index..];
        let phrase = |count: usize| &shortest[start..ends[count - 1].1];
        let common = |phrase: &str| titles.iter().all(|title| title.contains(phrase));
        if ends.len() <= best_count || !common(phrase(best_count + 1)) {
            continue;
        }
        // A common longer substring implies its shorter prefixes are common.
        let max = ends.partition_point(|&(_, end)| common(&shortest[start..end]));
        for count in (best_count + 1..=max).rev() {
            let candidate = phrase(count);
            // A guest on every track is a credit, not noise.
            let feature = matches!(
                candidate.split_whitespace().next(),
                Some("feat" | "feat." | "ft" | "ft." | "featuring" | "with")
            );
            if !feature
                && candidate.chars().any(char::is_alphabetic)
                && tracks
                    .iter()
                    .all(|track| remove_matching_phrase(&track.title, candidate).is_some())
            {
                best = Some(candidate.into());
                best_count = count;
                break;
            }
        }
    }
    best
}
