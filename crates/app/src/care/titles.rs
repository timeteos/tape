//! Album patterns and track-number affixes, with one patch per affected title.
use super::{F, Finding, FindingKind, Track, TrackEdit, V, fold};

pub(super) fn check_album(tracks: &[&Track], findings: &mut Vec<Finding>) {
    let shared = shared_phrase(tracks);
    for track in tracks {
        let mut reason = Vec::new();
        let mut parsed = number_affix(&track.title, track.track_number);
        let mut title = parsed
            .as_ref()
            .map_or_else(|| track.title.clone(), |(title, _)| title.clone());
        if let Some(phrase) = &shared {
            if let Some(cleaned) = remove_matching_phrase(&title, phrase) {
                title = cleaned;
                reason.push("Title contains a phrase shared by the album");
            } else if let Some(cleaned) = remove_matching_phrase(&track.title, phrase) {
                // The stripped number was part of the shared phrase.
                title = cleaned;
                parsed = None;
                reason.push("Title contains a phrase shared by the album");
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
            reason.push("Title contains a metadata credit");
        }
        if number.is_none()
            && let Some((cleaned, position)) = number_affix(&title, track.track_number)
        {
            title = cleaned;
            number = Some(position);
        }
        if number.is_some() {
            reason.push("Title contains the track number");
        }
        if title == track.title {
            continue;
        }
        let mut changes = vec![TrackEdit {
            track: track.id.clone(),
            field: F::Title,
            before: track.field(F::Title),
            after: Some(V::Title(title)),
        }];
        if let Some(number) = number {
            changes.push(TrackEdit {
                track: track.id.clone(),
                field: F::TrackNumber,
                before: track.field(F::TrackNumber),
                after: Some(V::TrackNumber(number)),
            });
        }
        findings.push(Finding {
            key: format!("title:{}", track.id.0),
            kind: FindingKind::CheckInfo,
            tracks: vec![track.id.clone()],
            subject: track.title.clone(),
            reason: reason.join(" · "),
            changes,
            exact: false,
        });
    }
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
            if candidate.chars().any(char::is_alphabetic)
                && !is_version_label(candidate)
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

fn remove_matching_phrase(title: &str, phrase: &str) -> Option<String> {
    if phrase.is_empty() {
        return None;
    }
    // Map normalized character boundaries back to the original title, so
    // case folding and whitespace never change the spelling of what remains.
    let mut normalized = String::new();
    let mut offsets = vec![(0, 0)];
    for (start, c) in title.char_indices() {
        if c.is_whitespace() {
            if normalized.ends_with(' ') {
                offsets.last_mut()?.1 = start + c.len_utf8();
                continue;
            }
            normalized.push(' ');
        } else {
            normalized.extend(c.to_lowercase());
        }
        offsets.push((normalized.len(), start + c.len_utf8()));
    }
    for (start, _) in normalized.match_indices(phrase) {
        let end = start + phrase.len();
        let before = normalized[..start].chars().next_back();
        let after = normalized[end..].chars().next();
        let joins_word = |c: char| c.is_alphanumeric() || matches!(c, '\'' | '’');
        if before.is_some_and(joins_word) || after.is_some_and(joins_word) {
            continue;
        }
        let (Ok(left), Ok(right)) = (
            offsets.binary_search_by_key(&start, |&(folded, _)| folded),
            offsets.binary_search_by_key(&end, |&(folded, _)| folded),
        ) else {
            continue;
        };
        let left = title[..offsets[left].1].trim_end();
        let right = title[offsets[right].1..].trim_start();
        let separator = |c: char| matches!(c, '-' | '–' | '—' | ':' | '|' | '_' | '/' | '•');
        let (left, right, wrapped) = [('(', ')'), ('[', ']'), ('{', '}')]
            .into_iter()
            .find_map(|(open, close)| {
                Some((left.strip_suffix(open)?, right.strip_prefix(close)?, true))
            })
            .unwrap_or((left, right, false));
        let left = left.trim_end();
        let right = right.trim_start();
        let left_delimited = left.ends_with(separator);
        let right_delimited = right.starts_with(separator);
        if !wrapped
            && !(left_delimited && (right.is_empty() || right_delimited)
                || right_delimited && left.is_empty())
        {
            continue;
        }
        let tail = right.trim_start_matches(|c: char| c.is_whitespace() || separator(c));
        let head = left.trim_end_matches(|c: char| c.is_whitespace() || separator(c));
        let cleaned = if left.is_empty() {
            tail.to_owned()
        } else if right.is_empty() {
            head.to_owned()
        } else if left_delimited && right_delimited {
            format!("{left} {tail}")
        } else {
            format!("{left} {right}")
        };
        if (head.is_empty() || tail.is_empty()) && is_version_label(&cleaned) {
            continue;
        }
        if cleaned.chars().any(char::is_alphanumeric) {
            return Some(cleaned.trim().into());
        }
    }
    None
}

fn is_version_label(title: &str) -> bool {
    let title =
        title.trim_matches(|c: char| c.is_whitespace() || matches!(c, '(' | ')' | '[' | ']'));
    let words = fold(title);
    words.split_whitespace().any(|word| {
        matches!(
            word,
            "remaster" | "remastered" | "edit" | "mix" | "remix" | "version" | "take" | "demo"
        )
    }) || matches!(
        words.as_str(),
        "live" | "acoustic" | "instrumental" | "mono" | "stereo"
    )
}

pub(super) fn number_affix(title: &str, expected: Option<u32>) -> Option<(String, u32)> {
    let title = title.trim();
    let (prefix, closing) = match title.as_bytes().first() {
        Some(b'[') => (&title[1..], Some(']')),
        Some(b'(') => (&title[1..], Some(')')),
        _ => (title, None),
    };
    let digits = prefix.bytes().take_while(u8::is_ascii_digit).count();
    let separator = |c: char| matches!(c, '-' | '–' | '—' | '.' | ':' | '_');
    if (1..=3).contains(&digits) {
        let rest = &prefix[digits..];
        let n: u32 = prefix[..digits].parse().ok()?;
        let remainder = match closing {
            Some(closing) => rest.strip_prefix(closing),
            None => ((rest.trim_start().starts_with(separator)
                || (prefix.starts_with('0') && rest.starts_with(char::is_whitespace)))
                && !rest
                    .strip_prefix('.')
                    .is_some_and(|fraction| fraction.starts_with(|c: char| c.is_ascii_digit())))
            .then_some(rest),
        };
        if n > 0
            && expected.is_none_or(|old| old == n)
            && (expected.is_some() || digits <= 2)
            && let Some(rest) = remainder
        {
            let cleaned = rest.trim_start_matches(|c: char| c.is_whitespace() || separator(c));
            if cleaned.chars().any(char::is_alphanumeric) {
                return Some((cleaned.into(), n));
            }
        }
    }
    // Trailing numbers need an existing position and a delimiter or padding.
    let expected = expected.filter(|&n| n > 0)?;
    let (suffix, opening) = match title.as_bytes().last() {
        Some(b']') => (&title[..title.len() - 1], Some('[')),
        Some(b')') => (&title[..title.len() - 1], Some('(')),
        _ => (title, None),
    };
    let digits = suffix.bytes().rev().take_while(u8::is_ascii_digit).count();
    let (head, number) = suffix.split_at(suffix.len() - digits);
    if number.parse::<u32>().ok()? != expected {
        return None;
    }
    let cleaned = match opening {
        Some(opening) => head.trim_end().strip_suffix(opening),
        None => head
            .trim_end()
            .strip_suffix(['-', '–', '—', ':', '_'])
            .or_else(|| {
                (number.starts_with('0') && head.ends_with(char::is_whitespace)).then_some(head)
            }),
    }?
    .trim_end();
    cleaned
        .chars()
        .any(char::is_alphanumeric)
        .then(|| (cleaned.into(), expected))
}
