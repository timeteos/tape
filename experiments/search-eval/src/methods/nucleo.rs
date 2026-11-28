//! Hummingbird's method: `nucleo_matcher` (fzf-like fuzzy matching) over
//! "artist", "album album-artist" and "title artist", by score.

use super::prefix::{Mode, Prefix};
use super::rank::Order;
use super::{Footprint, Method, Results};
use crate::library::Library;
use crate::text::FoldedWords;
use nucleo_matcher::pattern::{CaseMatching, Normalization, Pattern};
use nucleo_matcher::{Config, Matcher, Utf32Str};

pub struct Nucleo {
    matcher: Matcher,
    artists: Vec<String>,
    albums: Vec<String>,
    tracks: Vec<String>,
    order: Option<Order>,
}

impl Default for Nucleo {
    fn default() -> Self {
        Nucleo {
            matcher: Matcher::new(Config::DEFAULT),
            artists: Vec::new(),
            albums: Vec::new(),
            tracks: Vec::new(),
            order: None,
        }
    }
}

/// Items matching, best score first, ties alphabetical.
fn by_score(
    pattern: &Pattern,
    haystacks: &[String],
    matcher: &mut Matcher,
    tie: &[u32],
) -> Vec<usize> {
    let mut buf = Vec::new();
    let mut scored: Vec<(std::cmp::Reverse<u32>, u32, usize)> = Vec::new();
    for (i, text) in haystacks.iter().enumerate() {
        if let Some(score) = pattern.score(Utf32Str::new(text, &mut buf), matcher) {
            scored.push((std::cmp::Reverse(score), tie[i], i));
        }
    }
    scored.sort_unstable();
    scored.into_iter().map(|(_, _, i)| i).collect()
}

impl Method for Nucleo {
    fn name(&self) -> String {
        "nucleo".to_owned()
    }

    fn prepare(&mut self, library: &Library) -> Result<(), String> {
        self.artists = library.artists.clone();
        self.albums = library
            .albums
            .iter()
            .map(|a| format!("{} {}", a.title, a.artist))
            .collect();
        self.tracks = library
            .tracks
            .iter()
            .map(|t| format!("{} {}", t.title, t.artist))
            .collect();
        self.order = Some(Order::new(library));
        Ok(())
    }

    fn search(&mut self, query: &str) -> Results {
        if query.trim().is_empty() {
            return Results::default();
        }
        let pattern = Pattern::parse(query, CaseMatching::Smart, Normalization::Smart);
        let order = self.order.as_ref().expect("prepare first");
        Results {
            artists: by_score(&pattern, &self.artists, &mut self.matcher, &order.artists),
            albums: by_score(&pattern, &self.albums, &mut self.matcher, &order.albums),
            tracks: by_score(&pattern, &self.tracks, &mut self.matcher, &order.tracks),
            merged: None,
        }
    }

    fn footprint(&self) -> Footprint {
        let strings: usize = self
            .artists
            .iter()
            .chain(&self.albums)
            .chain(&self.tracks)
            .map(|s| s.len() + 24)
            .sum();
        Footprint {
            bytes: strings as u64,
            kind: "memory",
        }
    }
}

/// `prefix`, and `nucleo` only when it finds nothing.
pub struct PrefixNucleo {
    prefix: Prefix<FoldedWords>,
    nucleo: Nucleo,
}

impl Default for PrefixNucleo {
    fn default() -> Self {
        PrefixNucleo {
            prefix: Prefix::new(FoldedWords, Mode::Exact),
            nucleo: Nucleo::default(),
        }
    }
}

impl Method for PrefixNucleo {
    fn name(&self) -> String {
        "prefix-nucleo".to_owned()
    }

    fn prepare(&mut self, library: &Library) -> Result<(), String> {
        self.prefix.prepare(library)?;
        self.nucleo.prepare(library)
    }

    fn search(&mut self, query: &str) -> Results {
        let found = self.prefix.search(query);
        if found.is_empty() {
            self.nucleo.search(query)
        } else {
            found
        }
    }

    fn footprint(&self) -> Footprint {
        Footprint {
            bytes: self.prefix.footprint().bytes + self.nucleo.footprint().bytes,
            kind: "memory",
        }
    }
}
