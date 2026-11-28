//! The methods under test. Adding one is one line in [`all`].

use crate::library::{ItemId, Library};
use crate::queries::Section;
use crate::text::{AsciiWords, FoldedWords, JoinedWords};

pub mod like;
pub mod nucleo;
pub mod prefix;
pub mod rank;
pub mod trigram;
#[cfg(feature = "turso")]
pub mod turso;
#[cfg(feature = "turso")]
pub mod turso_trigram;

/// What the UI would show for a query, best first in each section (or as one
/// merged list when `merged` is `Some`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Results {
    pub artists: Vec<ItemId>,
    pub albums: Vec<ItemId>,
    pub tracks: Vec<ItemId>,
    pub merged: Option<Vec<(Section, ItemId)>>,
}

impl Results {
    pub fn is_empty(&self) -> bool {
        match &self.merged {
            Some(list) => list.is_empty(),
            None => self.artists.is_empty() && self.albums.is_empty() && self.tracks.is_empty(),
        }
    }

    pub fn total(&self) -> usize {
        match &self.merged {
            Some(list) => list.len(),
            None => self.artists.len() + self.albums.len() + self.tracks.len(),
        }
    }
}

/// Rough size a method keeps, for the report.
#[derive(Clone, Debug, Default)]
pub struct Footprint {
    pub bytes: u64,
    /// Where: `memory` or `disk`.
    pub kind: &'static str,
}

pub trait Method {
    fn name(&self) -> String;
    /// Build whatever the method needs. Timed.
    fn prepare(&mut self, library: &Library) -> Result<(), String>;
    /// What the UI would show, best first in each section.
    fn search(&mut self, query: &str) -> Results;
    /// Rough bytes it keeps, on disk or in memory, for the report.
    fn footprint(&self) -> Footprint {
        Footprint::default()
    }
}

/// Every method, in report order.
pub fn all() -> Vec<Box<dyn Method>> {
    use prefix::{Mode, Prefix};
    use rank::Typos;
    #[cfg_attr(not(feature = "turso"), allow(unused_mut))]
    let mut methods: Vec<Box<dyn Method>> = vec![
        Box::new(like::Like::default()),
        Box::new(Prefix::new(FoldedWords, Mode::Exact)),
        Box::new(Prefix::new(AsciiWords, Mode::Exact)),
        Box::new(Prefix::new(JoinedWords, Mode::Exact)),
        Box::new(Prefix::new(FoldedWords, Mode::Fallback(Typos::SameFirst))),
        Box::new(Prefix::new(FoldedWords, Mode::Fallback(Typos::AnyLetter))),
        Box::new(Prefix::new(JoinedWords, Mode::Fallback(Typos::SameFirst))),
        Box::new(Prefix::new(JoinedWords, Mode::Fallback(Typos::AnyLetter))),
        Box::new(Prefix::new(FoldedWords, Mode::Always(Typos::SameFirst))),
        Box::new(nucleo::Nucleo::default()),
        Box::new(nucleo::PrefixNucleo::default()),
        Box::new(trigram::TrigramMethod::default()),
        Box::new(trigram::TrigramMethod::new(700)),
        Box::new(trigram::TrigramMethod::new(800)),
    ];
    #[cfg(feature = "turso")]
    {
        use turso::{Flavor, TursoFts};
        use turso_trigram::{Rank, TursoTrigram};
        methods.push(Box::new(TursoFts::new(Flavor::Default)));
        methods.push(Box::new(TursoFts::new(Flavor::Ngram)));
        methods.push(Box::new(TursoFts::new(Flavor::Prefix)));
        methods.push(Box::new(TursoTrigram::new(Rank::Bm25)));
        methods.push(Box::new(TursoTrigram::new(Rank::Cut(50))));
        methods.push(Box::new(TursoTrigram::new(Rank::Cut(70))));
        methods.push(Box::new(TursoTrigram::new(Rank::Containment)));
        methods.push(Box::new(TursoTrigram::one_index(Rank::Bm25)));
        methods.push(Box::new(TursoTrigram::one_index(Rank::Cut(50))));
        methods.push(Box::new(TursoTrigram::unified(Rank::Bm25)));
        methods.push(Box::new(TursoTrigram::unified(Rank::Cut(50))));
    }
    methods
}

/// The methods whose name is in `names` (all of them when empty), or the
/// first name that is unknown.
pub fn select(names: &[String]) -> Result<Vec<Box<dyn Method>>, String> {
    let methods = all();
    if names.is_empty() {
        return Ok(methods);
    }
    let known: Vec<String> = methods.iter().map(|m| m.name()).collect();
    for n in names {
        if !known.contains(n) {
            return Err(format!("unknown method `{n}`; known: {}", known.join(", ")));
        }
    }
    Ok(methods
        .into_iter()
        .filter(|m| names.contains(&m.name()))
        .collect())
}
