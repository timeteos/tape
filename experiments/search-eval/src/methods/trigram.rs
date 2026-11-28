//! In-memory character trigram similarity on folded text: a fuzzy method that
//! survives typos and matches inside words.
//!
//! Each word is padded with two spaces in front and one behind
//! (`radio` -> `  r`, ` ra`, `rad`, `adi`, `dio`, `io `). A query's trigrams
//! are not padded behind, so that a query that is the start of a word has all
//! of its trigrams in that word. Score: the share of the query's trigrams
//! found in the item's text (containment, 0 to 1), then the same on the name
//! alone, then Jaccard on the name (prefers the shorter, closer name).
//!
//! Threshold: 0.6. A single wrong letter in the middle of a word spoils up to
//! three of its trigrams, so a typo in a word of 7 letters or more still
//! passes (5 of 8 trigrams = 0.62), while a short word with a typo, or
//! unrelated names that share a few trigrams by chance, do not.

use super::rank::Order;
use super::{Footprint, Method, Results};
use crate::library::Library;
use crate::text::{FoldedWords, Tokenizer};

pub(super) const THRESHOLD_PERMILLE: usize = 600;

pub(super) type Trigram = u64;

fn pack(a: char, b: char, c: char) -> Trigram {
    (u64::from(a as u32) << 42) | (u64::from(b as u32) << 21) | u64::from(c as u32)
}

/// Sorted, distinct trigrams of the words of a text.
pub(super) fn trigrams(words: &[String], pad_end: bool) -> Vec<Trigram> {
    let mut out = Vec::new();
    for w in words {
        let mut chars: Vec<char> = vec![' ', ' '];
        chars.extend(w.chars());
        if pad_end {
            chars.push(' ');
        }
        out.extend(chars.windows(3).map(|t| pack(t[0], t[1], t[2])));
    }
    out.sort_unstable();
    out.dedup();
    out
}

/// How many of the sorted lists' elements are in both.
fn shared(a: &[Trigram], b: &[Trigram]) -> usize {
    let (mut i, mut j, mut n) = (0, 0, 0);
    while i < a.len() && j < b.len() {
        match a[i].cmp(&b[j]) {
            std::cmp::Ordering::Less => i += 1,
            std::cmp::Ordering::Greater => j += 1,
            std::cmp::Ordering::Equal => {
                n += 1;
                i += 1;
                j += 1;
            }
        }
    }
    n
}

/// An item: the trigrams of its name, and of its name with the credit.
pub(super) struct Doc {
    name: Vec<Trigram>,
    full: Vec<Trigram>,
}

impl Doc {
    pub(super) fn new(name: &str, extra: &[&str]) -> Doc {
        let tok = FoldedWords;
        let name_words = tok.words(name);
        let mut full_words = name_words.clone();
        for e in extra {
            full_words.extend(tok.words(e));
        }
        Doc {
            name: trigrams(&name_words, true),
            full: trigrams(&full_words, true),
        }
    }
}

pub struct TrigramMethod {
    threshold: usize,
    artists: Vec<Doc>,
    albums: Vec<Doc>,
    tracks: Vec<Doc>,
    order: Option<Order>,
}

impl TrigramMethod {
    /// `threshold`: the share of the query's trigrams an item must contain, in
    /// thousandths.
    pub fn new(threshold: usize) -> Self {
        TrigramMethod {
            threshold,
            artists: Vec::new(),
            albums: Vec::new(),
            tracks: Vec::new(),
            order: None,
        }
    }
}

impl Default for TrigramMethod {
    fn default() -> Self {
        Self::new(THRESHOLD_PERMILLE)
    }
}

/// (best first: full containment, name containment, Jaccard), tie, item.
pub(super) type Scored = (std::cmp::Reverse<(usize, usize, usize)>, u32, usize);

/// `None` when below the threshold.
pub(super) fn score_doc(
    d: &Doc,
    query: &[Trigram],
    threshold: usize,
    tie: u32,
    id: usize,
) -> Option<Scored> {
    let full = shared(query, &d.full);
    if full * 1000 < threshold * query.len() {
        return None;
    }
    let name = shared(query, &d.name);
    let jaccard = name * 1000 / (query.len() + d.name.len() - name).max(1);
    Some((
        std::cmp::Reverse((
            full * 1000 / query.len(),
            name * 1000 / query.len(),
            jaccard,
        )),
        tie,
        id,
    ))
}

fn search_docs(docs: &[Doc], query: &[Trigram], tie: &[u32], threshold: usize) -> Vec<usize> {
    let mut scored: Vec<Scored> = docs
        .iter()
        .enumerate()
        .filter_map(|(i, d)| score_doc(d, query, threshold, tie[i], i))
        .collect();
    scored.sort_unstable();
    scored.into_iter().map(|(_, _, i)| i).collect()
}

impl Method for TrigramMethod {
    fn name(&self) -> String {
        if self.threshold == THRESHOLD_PERMILLE {
            "trigram".to_owned()
        } else {
            format!("trigram-{}", self.threshold / 10)
        }
    }

    fn prepare(&mut self, library: &Library) -> Result<(), String> {
        self.artists = library.artists.iter().map(|a| Doc::new(a, &[])).collect();
        self.albums = library
            .albums
            .iter()
            .map(|a| Doc::new(&a.title, &[&a.artist]))
            .collect();
        self.tracks = library
            .tracks
            .iter()
            .map(|t| Doc::new(&t.title, &[&t.artist, &t.album]))
            .collect();
        self.order = Some(Order::new(library));
        Ok(())
    }

    fn search(&mut self, query: &str) -> Results {
        let q = trigrams(&FoldedWords.words(query), false);
        if q.is_empty() {
            return Results::default();
        }
        let order = self.order.as_ref().expect("prepare first");
        Results {
            artists: search_docs(&self.artists, &q, &order.artists, self.threshold),
            albums: search_docs(&self.albums, &q, &order.albums, self.threshold),
            tracks: search_docs(&self.tracks, &q, &order.tracks, self.threshold),
            merged: None,
        }
    }

    fn footprint(&self) -> Footprint {
        let n: usize = self
            .artists
            .iter()
            .chain(&self.albums)
            .chain(&self.tracks)
            .map(|d| d.name.len() + d.full.len())
            .sum();
        Footprint {
            bytes: (n * 8) as u64,
            kind: "memory",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn words(s: &str) -> Vec<String> {
        FoldedWords.words(s)
    }

    #[test]
    fn a_prefix_is_contained_in_its_word() {
        let q = trigrams(&words("radi"), false);
        let d = trigrams(&words("radiohead"), true);
        assert_eq!(shared(&q, &d), q.len());
    }

    #[test]
    fn one_typo_passes_the_threshold_in_a_long_word() {
        let q = trigrams(&words("radohead"), false);
        let d = trigrams(&words("radiohead"), true);
        assert!(shared(&q, &d) * 1000 >= THRESHOLD_PERMILLE * q.len());
    }
}
