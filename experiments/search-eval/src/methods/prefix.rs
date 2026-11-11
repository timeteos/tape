//! Word-prefix search in memory, with or without typo tolerance, generic over
//! the tokenizer.

use super::rank::{Corpus, Query, Typos};
use super::{Footprint, Method, Results};
use crate::library::Library;
use crate::text::Tokenizer;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    /// Every query word starts a word, as typed.
    Exact,
    /// As typed; only when that finds nothing at all, allowing typos.
    Fallback(Typos),
    /// Matches as typed and with typos together, typed ones ranked above.
    Always(Typos),
}

pub struct Prefix<T: Tokenizer> {
    tok: T,
    mode: Mode,
    corpus: Option<Corpus>,
}

impl<T: Tokenizer> Prefix<T> {
    pub fn new(tok: T, mode: Mode) -> Self {
        Prefix {
            tok,
            mode,
            corpus: None,
        }
    }
}

impl<T: Tokenizer> Method for Prefix<T> {
    fn name(&self) -> String {
        let base = match self.mode {
            Mode::Exact => "prefix",
            Mode::Fallback(Typos::AnyLetter) => "prefix-typo-anyletter",
            Mode::Fallback(_) => "prefix-typo",
            Mode::Always(_) => "prefix-typo-always",
        };
        match self.tok.name() {
            "folded" => base.to_owned(),
            other => format!("{base}-{other}"),
        }
    }

    fn prepare(&mut self, library: &Library) -> Result<(), String> {
        self.corpus = Some(Corpus::build(library, &self.tok));
        Ok(())
    }

    fn search(&mut self, query: &str) -> Results {
        let corpus = self.corpus.as_ref().expect("prepare first");
        let q = Query::new(&self.tok, query);
        match self.mode {
            Mode::Exact => corpus.search(&q, Typos::Off),
            Mode::Fallback(typos) => {
                let found = corpus.search(&q, Typos::Off);
                if found.is_empty() {
                    corpus.search(&q, typos)
                } else {
                    found
                }
            }
            Mode::Always(typos) => corpus.search(&q, typos),
        }
    }

    fn footprint(&self) -> Footprint {
        Footprint {
            bytes: self.corpus.as_ref().map_or(0, Corpus::bytes),
            kind: "memory",
        }
    }
}
