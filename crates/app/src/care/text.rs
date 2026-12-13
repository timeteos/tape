//! Text helpers shared by the checks.
use unicode_normalization::{UnicodeNormalization, char::is_combining_mark};

/// Lowercase with single spaces.
pub(super) fn fold(s: &str) -> String {
    s.split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase()
}

/// The (last, first) parts of a "Last, First" name.
pub(super) fn inverted(name: &str) -> Option<(&str, &str)> {
    let (last, first) = name.split_once(',')?;
    let (last, first) = (last.trim(), first.trim());
    (!first.contains(',') && !last.is_empty() && !first.is_empty()).then_some((last, first))
}

/// A spelling-insensitive key for artist and album names: case, accents,
/// punctuation, "&" or "and", a leading "The" and "Last, First" order do not
/// change it.
pub(super) fn name_key(name: &str) -> String {
    let name = match inverted(name) {
        Some((last, first)) => format!("{first} {last}"),
        None => name.to_owned(),
    };
    let name = name
        .nfkd()
        .filter(|c| !is_combining_mark(*c))
        .collect::<String>();
    let name = name.to_lowercase().replace(['&', '+'], " and ");
    let words: Vec<_> = name
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(|w| if matches!(w, "et" | "und") { "and" } else { w })
        .collect();
    let words = match words.as_slice() {
        ["the", rest @ ..] if !rest.is_empty() => rest,
        all => all,
    };
    words.concat()
}

/// What joins artist names in one credit: "Disiz & Theodora", "A feat. B".
pub(super) const NAME_SEPARATORS: [&str; 12] = [
    " & ",
    ", ",
    " x ",
    " / ",
    " and ",
    " with ",
    " vs. ",
    " vs ",
    " feat. ",
    " feat ",
    " ft. ",
    " featuring ",
];

/// `text` cut at each of `separators` (ASCII, any case), the parts trimmed,
/// without blanks or repeats.
pub(super) fn split_names<'a>(text: &'a str, separators: &[&str]) -> Vec<&'a str> {
    let lower = text.to_ascii_lowercase();
    let mut parts: Vec<&str> = Vec::new();
    let (mut start, mut at) = (0, 0);
    while at < lower.len() {
        match separators
            .iter()
            .find(|sep| lower.as_bytes()[at..].starts_with(sep.as_bytes()))
        {
            Some(sep) => {
                parts.push(&text[start..at]);
                at += sep.len();
                start = at;
            }
            None => at += 1,
        }
    }
    parts.push(&text[start..]);
    let mut names: Vec<&str> = Vec::new();
    for part in parts.into_iter().map(str::trim) {
        if !part.is_empty() && !names.contains(&part) {
            names.push(part);
        }
    }
    names
}

pub(super) fn remove_matching_phrase(title: &str, phrase: &str) -> Option<String> {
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
        // Not ':': "Star Wars: Main Title" and "Symphony No. 5: I. Allegro" name a work.
        let separator = |c: char| matches!(c, '-' | '–' | '—' | '|' | '_' | '/' | '•');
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

pub(super) fn is_version_label(title: &str) -> bool {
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
        // "8-Bit World", "1-800-273-8255", "3-D": a separator between two words
        // is a position only when padded ("01-Intro") or the track's own number.
        let mut after = rest.chars();
        let tight =
            after.next().is_some_and(separator) && after.next().is_some_and(|c| !c.is_whitespace());
        let position = !tight || prefix.starts_with('0') || expected == Some(n);
        let remainder = match closing {
            Some(closing) => rest.strip_prefix(closing),
            None => ((rest.trim_start().starts_with(separator)
                || (prefix.starts_with('0') && rest.starts_with(char::is_whitespace)))
                && !rest
                    // "1.5" and "10:15" are one number, not a position.
                    .strip_prefix(['.', ':'])
                    .is_some_and(|fraction| fraction.starts_with(|c: char| c.is_ascii_digit())))
            .then_some(rest),
        };
        if n > 0
            && position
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
