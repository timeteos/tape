//! Album patterns, track-number affixes and credits inside titles, as one
//! finding per album.
use super::text::{fold, number_affix, remove_matching_phrase};
use super::{F, Finding, FindingKind, Fix, Track, TrackEdit, V};

pub(super) fn check(tracks: &[&Track]) -> Option<Finding> {
    let shared = shared_phrase(tracks);
    let mut changes = Vec::new();
    let mut reasons: Vec<&str> = Vec::new();
    let mut affected = Vec::new();
    for track in tracks {
        let mut note = |reason| {
            if !reasons.contains(&reason) {
                reasons.push(reason);
            }
        };
        let mut parsed = number_affix(&track.title, track.track_number);
        let mut title = parsed
            .as_ref()
            .map_or_else(|| track.title.clone(), |(title, _)| title.clone());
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
        for credit in super::credits(track) {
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
        affected.push(track.id.clone());
        changes.push(TrackEdit {
            track: track.id.clone(),
            field: F::Title,
            before: track.field(F::Title),
            after: V::Title(title),
        });
        if let Some(number) = number {
            changes.push(TrackEdit {
                track: track.id.clone(),
                field: F::TrackNumber,
                before: track.field(F::TrackNumber),
                after: V::TrackNumber(Some(number)),
            });
        }
    }
    if changes.is_empty() {
        return None;
    }
    let count = affected.len();
    let first = tracks[0];
    Some(Finding {
        key: format!("title-noise:{}", first.album_id.0),
        kind: FindingKind::TitleNoise,
        tracks: affected,
        subject: first
            .album
            .clone()
            .unwrap_or_else(|| first.artists.display()),
        reason: format!("{count} titles hold {}", reasons.join(", ")),
        fix: Some(Fix {
            action: format!("Clean {count} titles"),
            changes,
            input: None,
        }),
        exact: false,
    })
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
    if tracks.len() < 2 {
        return None;
    }
    let album = fold(tracks[0].album.as_deref()?);
    let titles: Vec<_> = tracks.iter().map(|track| fold(&track.title)).collect();
    let shortest = titles.iter().min_by_key(|title| title.len())?;
    if titles.iter().all(|title| title == shortest) {
        return None;
    }
    // Prefer a known credit to a coincidental common phrase.
    for credit in super::credits(tracks[0]).map(fold) {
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
                && candidate != album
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
