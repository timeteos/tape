//! Text search: folding names into words, and what the full-text index is
//! given and asked.
//!
//! The index (`tracks_search`, see [`crate::schema`]) tokenizes into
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
pub(crate) fn words(text: &str) -> Vec<String> {
    fold(text)
        .split(|c: char| !c.is_alphanumeric())
        .filter(|word| !word.is_empty())
        .map(str::to_owned)
        .collect()
}

/// What the index holds for a name: `four tet` is `  four   tet `.
pub(crate) fn indexed(text: &str) -> String {
    words(text)
        .iter()
        .map(|word| format!("  {word} "))
        .collect()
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

/// The same terms, each restricted to columns with a boost
/// (`search_album:"  f"^2 OR search_credit:"  f"^1 OR ...`): the index
/// scores a term only in the columns named. `None` when the text has no
/// word. The columns are ours, and words hold no query syntax.
pub(crate) fn query_in(text: &str, columns: &[(&str, u32)]) -> Option<String> {
    let terms = terms(&words(text));
    if terms.is_empty() || columns.is_empty() {
        return None;
    }
    let mut parts = Vec::with_capacity(terms.len() * columns.len());
    for term in &terms {
        for (column, boost) in columns {
            parts.push(format!("{column}:\"{term}\"^{boost}"));
        }
    }
    Some(parts.join(" OR "))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_column_query_names_the_column_and_boost_of_each_term() {
        assert_eq!(
            query_in("tet", &[("search_album", 2), ("search_credit", 1)]).as_deref(),
            Some(
                r#"search_album:"  t"^2 OR search_credit:"  t"^1 OR search_album:" te"^2 OR search_credit:" te"^1 OR search_album:"tet"^2 OR search_credit:"tet"^1"#
            )
        );
        assert_eq!(query_in("...", &[("search_artist", 1)]), None);
    }

    #[test]
    fn folds_accents_case_and_apostrophes() {
        assert_eq!(words("Björk – Don’t Play"), ["bjork", "dont", "play"]);
        assert_eq!(words("AC/DC"), ["ac", "dc"]);
        assert!(words("!!!").is_empty());
        assert!(words("   ").is_empty());
    }

    #[test]
    fn maps_the_letters_nfkd_keeps() {
        assert_eq!(words("Mø"), ["mo"]);
        assert_eq!(
            words("Ænima Łódź Đorđe Œuvre Straße STRAẞE"),
            ["aenima", "lodz", "dorde", "oeuvre", "strasse", "strasse"]
        );
        assert_eq!(fold("Ǆ ﬁ"), "dz fi");
    }

    #[test]
    fn non_latin_is_kept() {
        assert_eq!(words("宇多田ヒカル"), ["宇多田ヒカル"]);
    }

    #[test]
    fn a_name_is_indexed_as_padded_words() {
        assert_eq!(indexed("Four Tet"), "  four   tet ");
        assert_eq!(indexed(""), "");
    }

    #[test]
    fn a_query_is_its_distinct_start_padded_trigrams() {
        assert_eq!(query("tet").as_deref(), Some(r#""  t" OR " te" OR "tet""#));
        // Both words, no duplicate: `  f`, ` fo`, `fo`... and the shared ones once.
        let q = query("Four Four").unwrap();
        assert_eq!(q, r#""  f" OR " fo" OR "fou" OR "our""#);
        assert_eq!(query("  ...  "), None);
    }
}
