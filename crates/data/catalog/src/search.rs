//! Text search: folding names into words, and what the full-text index is
//! given and asked.
//!
//! The index (`search_entries_fts`, see [`crate::schema`]) tokenizes into
//! trigrams, spaces included. A name is stored as its folded words, each
//! padded with two spaces before and one after (`Four Tet` is
//! `"  four   tet "`), so a word's first letters have trigrams of their own
//! (`"  f"`, `" fo"`). A query is folded the same way; its terms are the
//! trigrams of each word padded with two spaces before, none after, so that
//! a half-typed word matches. Any term in common is a match, and the score
//! says how many (BM25): a typo still shares most of its trigrams.

use unicode_normalization::UnicodeNormalization;
use unicode_normalization::char::is_combining_mark;

/// Apostrophes are dropped, not split on: `don't` is `dont`.
fn is_apostrophe(c: char) -> bool {
    matches!(c, '\'' | '\u{2019}' | '`')
}

/// NFKD, combining marks and apostrophes dropped, the letters NFKD keeps
/// (`ø`, `ł`, `đ`, `æ`, `œ`, `ß`) written as what someone without them
/// types, lower case.
fn fold(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.nfkd() {
        if is_combining_mark(c) || is_apostrophe(c) {
            continue;
        }
        match c {
            '\u{f8}' | '\u{d8}' => out.push('o'),
            '\u{142}' | '\u{141}' => out.push('l'),
            '\u{111}' | '\u{110}' => out.push('d'),
            '\u{e6}' | '\u{c6}' => out.push_str("ae"),
            '\u{153}' | '\u{152}' => out.push_str("oe"),
            '\u{df}' | '\u{1e9e}' => out.push_str("ss"),
            c => out.extend(c.to_lowercase()),
        }
    }
    out
}

/// The words of a text, folded, split on anything that is not a letter or
/// a digit.
pub fn words(text: &str) -> Vec<String> {
    fold(text)
        .split(|c: char| !c.is_alphanumeric())
        .filter(|word| !word.is_empty())
        .map(str::to_owned)
        .collect()
}

/// What the index holds for an entity's names: the distinct folded words
/// across all `fields`, each padded as `"  word "`. Deduplicating words stops
/// a word repeated across artist, album and title (e.g. a self-titled album)
/// from inflating BM25 term frequency above a shorter exact entity match.
pub(crate) fn indexed_fields(fields: &[&str]) -> String {
    let mut all = Vec::new();
    for field in fields {
        all.extend(words(field));
    }
    all.sort_unstable();
    all.dedup();
    all.iter().map(|word| format!("  {word} ")).collect()
}

/// The distinct trigrams of the words, each padded at its start.
fn terms(words: &[String]) -> Vec<String> {
    let mut terms = Vec::new();
    for word in words {
        let chars: Vec<char> = "  ".chars().chain(word.chars()).collect();
        for trigram in chars.windows(3) {
            terms.push(trigram.iter().collect::<String>());
        }
    }
    terms.sort_unstable();
    terms.dedup();
    terms
}

/// The index query for a text: its terms, quoted and ORed
/// (`"  f" OR " fo" OR "fou"`). `None` when the text has no word. Words hold
/// letters and digits only, so no query syntax gets through.
pub(crate) fn query(text: &str) -> Option<String> {
    let terms = terms(&words(text));
    if terms.is_empty() {
        return None;
    }
    Some(
        terms
            .iter()
            .map(|term| format!("\"{term}\""))
            .collect::<Vec<_>>()
            .join(" OR "),
    )
}

#[cfg(test)]
mod tests;
