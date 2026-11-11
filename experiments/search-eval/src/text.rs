//! Text folding and tokenizers. A word-based method is generic over
//! [`Tokenizer`]: a new tokenizer is one small struct plus one line in
//! `methods::all()`.

use unicode_normalization::UnicodeNormalization;
use unicode_normalization::char::is_combining_mark;

/// Apostrophes are dropped, not split on: `don't` is `dont`.
fn is_apostrophe(c: char) -> bool {
    matches!(c, '\'' | '\u{2019}' | '`')
}

/// NFKD, combining marks and apostrophes dropped, lower case.
pub fn fold(text: &str) -> String {
    text.nfkd()
        .filter(|c| !is_combining_mark(*c))
        .filter(|c| !is_apostrophe(*c))
        .flat_map(char::to_lowercase)
        .collect()
}

/// What someone without the accented keys types: marks dropped and a few
/// letters that NFKD leaves alone mapped by hand. Case and punctuation stay.
pub fn strip_accents(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.nfkd().filter(|c| !is_combining_mark(*c)) {
        match ascii_equivalent(c) {
            Some(s) => out.push_str(s),
            None => out.push(c),
        }
    }
    out
}

fn ascii_equivalent(c: char) -> Option<&'static str> {
    Some(match c {
        '\u{f8}' => "o",
        '\u{d8}' => "O",
        '\u{142}' => "l",
        '\u{141}' => "L",
        '\u{111}' => "d",
        '\u{110}' => "D",
        '\u{e6}' => "ae",
        '\u{c6}' => "AE",
        '\u{153}' => "oe",
        '\u{152}' => "OE",
        '\u{df}' => "ss",
        _ => return None,
    })
}

pub trait Tokenizer {
    /// Short name, used in method names.
    fn name(&self) -> &'static str;
    /// The words of a text, in order.
    fn words(&self, text: &str) -> Vec<String>;
    /// The words an item can be found by; more spellings than `words` if the
    /// tokenizer wants them. Queries always use `words`.
    fn index_words(&self, text: &str) -> Vec<String> {
        self.words(text)
    }
}

/// Default: folded, then split on anything not alphanumeric.
#[derive(Clone, Copy, Debug, Default)]
pub struct FoldedWords;

impl Tokenizer for FoldedWords {
    fn name(&self) -> &'static str {
        "folded"
    }

    fn words(&self, text: &str) -> Vec<String> {
        split_words(&fold(text))
    }
}

/// Like [`FoldedWords`], also mapping letters NFKD keeps (o with stroke, ...).
#[derive(Clone, Copy, Debug, Default)]
pub struct AsciiWords;

impl Tokenizer for AsciiWords {
    fn name(&self) -> &'static str {
        "ascii"
    }

    fn words(&self, text: &str) -> Vec<String> {
        split_words(&fold(&strip_accents(text)))
    }
}

/// Like [`AsciiWords`], and a punctuated word is found under every spelling:
/// `AC/DC` by `ac`, `dc` and `acdc`, `Ain't` by `ain t` and `aint`, `M.B.O.` by
/// `mbo`.
#[derive(Clone, Copy, Debug, Default)]
pub struct JoinedWords;

impl Tokenizer for JoinedWords {
    fn name(&self) -> &'static str {
        "joined"
    }

    fn words(&self, text: &str) -> Vec<String> {
        AsciiWords.words(text)
    }

    fn index_words(&self, text: &str) -> Vec<String> {
        let stripped = strip_accents(text);
        let mut out = Vec::new();
        for chunk in stripped.split_whitespace() {
            let lower = chunk.to_lowercase();
            let parts = split_words(&lower);
            if parts.len() > 1 {
                out.push(parts.concat());
            }
            out.extend(parts);
        }
        out
    }
}

fn split_words(folded: &str) -> Vec<String> {
    folded
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(str::to_owned)
        .collect()
}

/// The folded words joined by one space: the identity of a name.
pub fn normalized(text: &str) -> String {
    FoldedWords.words(text).join(" ")
}

/// A prefix of at most `n` characters (never splits a character).
pub fn take_chars(text: &str, n: usize) -> String {
    text.chars().take(n).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn folds_accents_case_and_apostrophes() {
        assert_eq!(
            FoldedWords.words("Björk – Don’t Play"),
            ["bjork", "dont", "play"]
        );
        assert_eq!(normalized("AC/DC"), "ac dc");
        assert_eq!(normalized("!!!"), "");
    }

    #[test]
    fn ascii_tokenizer_maps_stroked_letters() {
        assert_eq!(FoldedWords.words("Mø"), ["mø"]);
        assert_eq!(AsciiWords.words("Mø"), ["mo"]);
        assert_eq!(strip_accents("Ænima Łódź"), "AEnima Lodz");
    }

    #[test]
    fn joined_tokenizer_indexes_every_spelling() {
        assert_eq!(JoinedWords.index_words("AC/DC"), ["acdc", "ac", "dc"]);
        assert_eq!(
            JoinedWords.index_words("Ain’t Mø"),
            ["aint", "ain", "t", "mo"]
        );
        assert_eq!(JoinedWords.index_words("M.B.O."), ["mbo", "m", "b", "o"]);
        // Queries and ranking still see plain words.
        assert_eq!(JoinedWords.words("Ain’t"), ["aint"]);
    }

    #[test]
    fn non_latin_is_kept() {
        assert_eq!(FoldedWords.words("宇多田ヒカル"), ["宇多田ヒカル"]);
        assert_eq!(take_chars("宇多田ヒカル", 2), "宇多");
    }
}
