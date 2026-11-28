//! Matching and ranking shared by the word-based methods.
//!
//! Matching: every query word must start a word of the item (with typos
//! allowed, if asked). Ranking, best first:
//! - artists: every word starts a word of the artist. Level 0 the name equals
//!   the query, 1 it starts with it, 2 the rest.
//! - albums: every word in the album or the album artist, at least one in the
//!   album title. Level 0/1/2 on the title, as for artists.
//! - tracks: level 0 the title equals the query, 1 it starts with it, 2 every
//!   word is in the title, 3 the rest.
//!
//! Fewer corrected letters rank first, so what is found as typed is above
//! anything found by correcting a typo (`radohead` puts Radiohead's tracks,
//! one letter off, above "Redhead Girl", two letters off, although the latter
//! has the word in its title). Then the level; then alphabetical (tracks:
//! artist, album, disc, track number, title). Without typo tolerance every
//! hit has 0 corrected letters and only the level and the order count.

use crate::library::{ItemId, Library};
use crate::methods::Results;
use crate::text::{Tokenizer, normalized};
use std::collections::HashMap;

/// Cost of a word that does not match.
pub const NONE: u8 = u8::MAX;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Typos {
    Off,
    /// 1 edit from 4 letters, 2 from 8; the first letter must be right.
    SameFirst,
    /// The same, any letter may be wrong.
    AnyLetter,
}

/// Position of each item in the alphabetical order, used to break ties.
pub struct Order {
    pub tracks: Vec<u32>,
    pub albums: Vec<u32>,
    pub artists: Vec<u32>,
}

fn positions<K: Ord>(keys: Vec<K>) -> Vec<u32> {
    let mut ids: Vec<usize> = (0..keys.len()).collect();
    ids.sort_by(|a, b| keys[*a].cmp(&keys[*b]).then(a.cmp(b)));
    let mut out = vec![0; keys.len()];
    for (position, id) in ids.into_iter().enumerate() {
        out[id] = position as u32;
    }
    out
}

impl Order {
    pub fn new(library: &Library) -> Order {
        Order {
            artists: positions(library.artists.iter().map(|a| normalized(a)).collect()),
            albums: positions(
                library
                    .albums
                    .iter()
                    .map(|a| (normalized(&a.title), normalized(&a.artist)))
                    .collect(),
            ),
            tracks: positions(
                library
                    .tracks
                    .iter()
                    .map(|t| {
                        (
                            normalized(&t.artist),
                            normalized(&t.album),
                            t.disc,
                            t.track,
                            normalized(&t.title),
                        )
                    })
                    .collect(),
            ),
        }
    }
}

/// A name as word ids into the vocabulary, plus its folded text.
pub struct Name {
    pub words: Vec<u32>,
    pub joined: String,
}

pub struct TrackDoc {
    pub title: Name,
    pub artist: Name,
    pub album: Name,
}

pub struct AlbumDoc {
    pub title: Name,
    pub artist: Name,
}

pub struct Corpus {
    pub vocab: Vec<String>,
    pub tracks: Vec<TrackDoc>,
    pub albums: Vec<AlbumDoc>,
    pub artists: Vec<Name>,
    pub order: Order,
}

struct VocabBuilder<'a> {
    tok: &'a dyn Tokenizer,
    words: Vec<String>,
    ids: HashMap<String, u32>,
}

impl VocabBuilder<'_> {
    fn name(&mut self, text: &str) -> Name {
        let joined = self.tok.words(text).join(" ");
        let ids = self
            .tok
            .index_words(text)
            .into_iter()
            .map(|w| {
                if let Some(id) = self.ids.get(&w) {
                    return *id;
                }
                let id = self.words.len() as u32;
                self.ids.insert(w.clone(), id);
                self.words.push(w);
                id
            })
            .collect();
        Name { words: ids, joined }
    }
}

impl Corpus {
    pub fn build(library: &Library, tok: &dyn Tokenizer) -> Corpus {
        let mut v = VocabBuilder {
            tok,
            words: Vec::new(),
            ids: HashMap::new(),
        };
        let tracks = library
            .tracks
            .iter()
            .map(|t| TrackDoc {
                title: v.name(&t.title),
                artist: v.name(&t.artist),
                album: v.name(&t.album),
            })
            .collect();
        let albums = library
            .albums
            .iter()
            .map(|a| AlbumDoc {
                title: v.name(&a.title),
                artist: v.name(&a.artist),
            })
            .collect();
        let artists = library.artists.iter().map(|a| v.name(a)).collect();
        Corpus {
            vocab: v.words,
            tracks,
            albums,
            artists,
            order: Order::new(library),
        }
    }

    /// Rough bytes in memory.
    pub fn bytes(&self) -> u64 {
        let name = |n: &Name| (n.joined.len() + n.words.len() * 4 + 48) as u64;
        let vocab: u64 = self.vocab.iter().map(|w| w.len() as u64 + 24 + 16).sum();
        let tracks: u64 = self
            .tracks
            .iter()
            .map(|t| name(&t.title) + name(&t.artist) + name(&t.album))
            .sum();
        let albums: u64 = self
            .albums
            .iter()
            .map(|a| name(&a.title) + name(&a.artist))
            .sum();
        let artists: u64 = self.artists.iter().map(name).sum();
        let order = (self.order.tracks.len() + self.order.albums.len() + self.order.artists.len())
            as u64
            * 4;
        vocab + tracks + albums + artists + order
    }
}

/// The words of a query, in the tokenizer's terms.
pub struct Query {
    pub words: Vec<String>,
    pub joined: String,
}

impl Query {
    pub fn new(tok: &dyn Tokenizer, text: &str) -> Query {
        let words = tok.words(text);
        Query {
            joined: words.join(" "),
            words,
        }
    }
}

/// Edit distance (optimal string alignment: a swap of neighbours is one edit)
/// from `q` to the closest start of `w`.
pub fn prefix_distance(q: &[char], w: &[char]) -> usize {
    let (n, m) = (q.len(), w.len());
    let mut d = vec![vec![0usize; m + 1]; n + 1];
    for (i, row) in d.iter_mut().enumerate() {
        row[0] = i;
    }
    for (j, cell) in d[0].iter_mut().enumerate() {
        *cell = j;
    }
    for i in 1..=n {
        for j in 1..=m {
            let cost = usize::from(q[i - 1] != w[j - 1]);
            d[i][j] = (d[i - 1][j] + 1)
                .min(d[i][j - 1] + 1)
                .min(d[i - 1][j - 1] + cost);
            if i > 1 && j > 1 && q[i - 1] == w[j - 2] && q[i - 2] == w[j - 1] {
                d[i][j] = d[i][j].min(d[i - 2][j - 2] + 1);
            }
        }
    }
    d[n].iter().copied().min().unwrap_or(usize::MAX)
}

/// Edits allowed for a query word of `len` letters.
pub fn budget(len: usize) -> usize {
    match len {
        0..=3 => 0,
        4..=7 => 1,
        _ => 2,
    }
}

/// For each query word, the cost of every vocabulary word: 0 when the word
/// starts with it, the number of corrections when typos are allowed and it is
/// close enough, [`NONE`] otherwise.
pub struct Costs {
    per_word: Vec<Vec<u8>>,
}

impl Costs {
    fn best(&self, k: usize, ids: &[u32]) -> u8 {
        ids.iter()
            .map(|i| self.per_word[k][*i as usize])
            .min()
            .unwrap_or(NONE)
    }

    /// Every query word matches some word of one of `parts`; the corrected
    /// letters in all.
    fn total(&self, parts: &[&[u32]]) -> Option<u32> {
        let mut total = 0u32;
        for k in 0..self.per_word.len() {
            let best = parts.iter().map(|p| self.best(k, p)).min().unwrap_or(NONE);
            if best == NONE {
                return None;
            }
            total += u32::from(best);
        }
        Some(total)
    }

    fn any_in(&self, ids: &[u32]) -> bool {
        (0..self.per_word.len()).any(|k| self.best(k, ids) != NONE)
    }

    fn all_in(&self, ids: &[u32]) -> bool {
        (0..self.per_word.len()).all(|k| self.best(k, ids) != NONE)
    }
}

pub struct Hit {
    pub id: ItemId,
    /// Letters corrected to make the item match.
    pub corrected: u32,
}

impl Corpus {
    pub fn costs(&self, q: &Query, typos: Typos) -> Costs {
        let per_word = q
            .words
            .iter()
            .map(|qw| {
                let qc: Vec<char> = qw.chars().collect();
                let allowed = budget(qc.len());
                self.vocab
                    .iter()
                    .map(|w| {
                        if w.starts_with(qw.as_str()) {
                            return 0;
                        }
                        if typos == Typos::Off || allowed == 0 || w.len() + allowed < qc.len() {
                            return NONE;
                        }
                        if typos == Typos::SameFirst && w.chars().next() != qc.first().copied() {
                            return NONE;
                        }
                        let wc: Vec<char> = w.chars().take(qc.len() + allowed).collect();
                        let d = prefix_distance(&qc, &wc);
                        if d <= allowed { d as u8 } else { NONE }
                    })
                    .collect()
            })
            .collect();
        Costs { per_word }
    }

    pub fn match_artists(&self, costs: &Costs) -> Vec<Hit> {
        let mut hits = Vec::new();
        for (id, a) in self.artists.iter().enumerate() {
            if let Some(corrected) = costs.total(&[&a.words]) {
                hits.push(Hit { id, corrected });
            }
        }
        hits
    }

    pub fn match_albums(&self, costs: &Costs) -> Vec<Hit> {
        let mut hits = Vec::new();
        for (id, a) in self.albums.iter().enumerate() {
            if !costs.any_in(&a.title.words) {
                continue;
            }
            if let Some(corrected) = costs.total(&[&a.title.words, &a.artist.words]) {
                hits.push(Hit { id, corrected });
            }
        }
        hits
    }

    pub fn match_tracks(&self, costs: &Costs) -> Vec<Hit> {
        let mut hits = Vec::new();
        for (id, t) in self.tracks.iter().enumerate() {
            if let Some(corrected) = costs.total(&[&t.title.words, &t.artist.words, &t.album.words])
            {
                hits.push(Hit { id, corrected });
            }
        }
        hits
    }

    /// Match with the given tolerance and rank.
    pub fn search(&self, q: &Query, typos: Typos) -> Results {
        if q.words.is_empty() {
            return Results::default();
        }
        let costs = self.costs(q, typos);
        self.rank(
            q,
            &costs,
            self.match_artists(&costs),
            self.match_albums(&costs),
            self.match_tracks(&costs),
        )
    }

    /// Order hits found by any means (a database, say) with the shared rules.
    pub fn rank(
        &self,
        q: &Query,
        costs: &Costs,
        artists: Vec<Hit>,
        albums: Vec<Hit>,
        tracks: Vec<Hit>,
    ) -> Results {
        let name_level = |joined: &str| {
            if joined == q.joined {
                0
            } else if joined.starts_with(&q.joined) {
                1
            } else {
                2
            }
        };
        Results {
            artists: sorted(
                artists,
                |h| name_level(&self.artists[h.id].joined),
                &self.order.artists,
            ),
            albums: sorted(
                albums,
                |h| name_level(&self.albums[h.id].title.joined),
                &self.order.albums,
            ),
            tracks: sorted(
                tracks,
                |h| {
                    let title = &self.tracks[h.id].title;
                    if title.joined == q.joined {
                        0
                    } else if title.joined.starts_with(&q.joined) {
                        1
                    } else if costs.all_in(&title.words) {
                        2
                    } else {
                        3
                    }
                },
                &self.order.tracks,
            ),
            merged: None,
        }
    }
}

/// Fewer corrected letters first (so what is found as typed comes first),
/// then level, then alphabetical.
fn sorted(hits: Vec<Hit>, level: impl Fn(&Hit) -> u8, tie: &[u32]) -> Vec<ItemId> {
    let mut keyed: Vec<((u32, u8, u32), ItemId)> = hits
        .into_iter()
        .map(|h| ((h.corrected, level(&h), tie[h.id]), h.id))
        .collect();
    keyed.sort_unstable();
    keyed.into_iter().map(|(_, id)| id).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn chars(s: &str) -> Vec<char> {
        s.chars().collect()
    }

    #[test]
    fn distance_to_the_closest_start() {
        assert_eq!(prefix_distance(&chars("radiohead"), &chars("radiohead")), 0);
        assert_eq!(prefix_distance(&chars("rad"), &chars("radiohead")), 0);
        assert_eq!(prefix_distance(&chars("radohead"), &chars("radiohead")), 1);
        assert_eq!(prefix_distance(&chars("raidohead"), &chars("radiohead")), 1);
        assert_eq!(prefix_distance(&chars("radohead"), &chars("redhead")), 2);
        assert_eq!(prefix_distance(&chars("abc"), &chars("xyz")), 3);
    }

    #[test]
    fn budget_grows_with_length() {
        assert_eq!([3, 4, 7, 8].map(budget), [0, 1, 1, 2]);
    }
}
