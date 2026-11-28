//! The run: queries are planned once per seed, then every method answers all
//! of them, so a run depends on the seeds and the library only.

use crate::library::Library;
use crate::methods::{Footprint, Method, Results};
use crate::queries::{Counts, Planned, Section, plan};
use crate::score::{Ranks, SHOWN, absent_gain, gain, ranks};
use crate::text::normalized;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::time::Instant;

thread_local! {
    static IN_METHOD: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Whether this thread is inside a method call (a panic there is expected to
/// be caught and counted, so a panic hook may stay quiet).
pub fn in_method() -> bool {
    IN_METHOD.with(std::cell::Cell::get)
}

/// Call into a method, turning a panic into `Err`.
fn guarded<T>(f: impl FnOnce() -> T) -> Result<T, ()> {
    IN_METHOD.with(|c| c.set(true));
    let out = catch_unwind(AssertUnwindSafe(f)).map_err(|_| ());
    IN_METHOD.with(|c| c.set(false));
    out
}

#[derive(Clone, Debug)]
pub struct Options {
    pub seeds: Vec<u64>,
    pub counts: Counts,
    /// Write 0 for every duration, so that two runs can be compared byte for byte.
    pub no_timings: bool,
}

/// One answered query.
#[derive(Clone, Debug)]
pub struct Row {
    pub seed: u64,
    pub method: String,
    pub section: Section,
    pub target: String,
    pub query_type: &'static str,
    pub weight: u32,
    pub query: String,
    pub ranks: Ranks,
    pub gain: f64,
    pub artists_shown: usize,
    pub albums_shown: usize,
    pub tracks_shown: usize,
    pub micros: u64,
    /// What came first in the target's section (all sections for `absent`),
    /// kept for failures only.
    pub first_shown: String,
    /// The method panicked on this query: counted as an empty result.
    pub failed: bool,
}

#[derive(Clone, Debug)]
pub struct MethodInfo {
    pub name: String,
    pub prepare_micros: u64,
    pub footprint: Footprint,
    pub errors: usize,
    /// `prepare` failed: the method answered nothing.
    pub prepare_error: Option<String>,
}

#[derive(Clone, Debug)]
pub struct Evaluation {
    pub rows: Vec<Row>,
    pub methods: Vec<MethodInfo>,
    pub options: Options,
}

/// Folded names of every item, computed once.
struct Keys {
    tracks: Vec<String>,
    albums: Vec<String>,
    artists: Vec<String>,
}

impl Keys {
    fn new(library: &Library) -> Keys {
        Keys {
            tracks: library
                .tracks
                .iter()
                .map(|t| normalized(&t.title))
                .collect(),
            albums: library
                .albums
                .iter()
                .map(|a| normalized(&a.title))
                .collect(),
            artists: library.artists.iter().map(|a| normalized(a)).collect(),
        }
    }
}

fn describe(library: &Library, section: Section, id: usize) -> String {
    match section {
        Section::Track => format!(
            "{} - {}",
            library.tracks[id].title, library.tracks[id].artist
        ),
        Section::Album => format!(
            "{} - {}",
            library.albums[id].title, library.albums[id].artist
        ),
        _ => library.artists[id].clone(),
    }
}

fn first_shown(library: &Library, section: Section, results: &Results) -> String {
    if let Some(merged) = &results.merged {
        return match merged.first() {
            Some(&(s, id)) => format!("{}: {}", s.as_str(), describe(library, s, id)),
            None => "(nothing)".to_owned(),
        };
    }
    let first = |s: Section, list: &[usize]| list.first().map(|id| (s, describe(library, s, *id)));
    let found = match section {
        Section::Artist => first(Section::Artist, &results.artists),
        Section::Album => first(Section::Album, &results.albums),
        Section::Track => first(Section::Track, &results.tracks),
        Section::Absent => first(Section::Artist, &results.artists)
            .or_else(|| first(Section::Album, &results.albums))
            .or_else(|| first(Section::Track, &results.tracks)),
    };
    match found {
        Some((s, text)) if section == Section::Absent => format!("{}: {text}", s.as_str()),
        Some((_, text)) => text,
        None => "(nothing)".to_owned(),
    }
}

fn score_query(keys: &Keys, q: &Planned, results: &Results) -> (Ranks, f64) {
    let Some(target) = &q.target else {
        return (Ranks::default(), absent_gain(results.total()));
    };
    if let Some(merged) = &results.merged {
        let Some(raw) = merged
            .iter()
            .position(|&(section, id)| section == q.section && id == target.id)
        else {
            return (Ranks::default(), 0.0);
        };
        let key_of = |section: Section, id: usize| match section {
            Section::Track => &keys.tracks[id],
            Section::Album => &keys.albums[id],
            _ => &keys.artists[id],
        };
        let adjusted = merged[..raw]
            .iter()
            .filter(|&&(section, id)| section != q.section || key_of(section, id) != &target.key)
            .count();
        let r = Ranks {
            raw: Some(raw),
            adjusted: Some(adjusted),
            display: Some(raw),
        };
        return (r, gain(r.adjusted));
    }
    let (a, l) = (
        results.artists.len().min(SHOWN),
        results.albums.len().min(SHOWN),
    );
    let r = match q.section {
        Section::Track => ranks(
            &results.tracks,
            target.id,
            &target.key,
            |i| keys.tracks[i].clone(),
            a + l,
        ),
        Section::Album => ranks(
            &results.albums,
            target.id,
            &target.key,
            |i| keys.albums[i].clone(),
            a,
        ),
        _ => ranks(
            &results.artists,
            target.id,
            &target.key,
            |i| keys.artists[i].clone(),
            0,
        ),
    };
    (r, gain(r.adjusted))
}

/// Run every method on the queries of every seed.
pub fn run(
    library: &Library,
    absent: &[(String, String)],
    methods: &mut [Box<dyn Method>],
    options: &Options,
) -> Evaluation {
    let keys = Keys::new(library);
    let plans: Vec<(u64, Vec<Planned>)> = options
        .seeds
        .iter()
        .map(|seed| (*seed, plan(library, *seed, &options.counts, absent)))
        .collect();
    let mut rows = Vec::new();
    let mut infos = Vec::new();
    for method in methods.iter_mut() {
        let name = method.name();
        let start = Instant::now();
        let prepared = guarded(|| method.prepare(library))
            .unwrap_or_else(|_| Err("prepare panicked".to_owned()));
        let prepare_micros = if options.no_timings {
            0
        } else {
            start.elapsed().as_micros() as u64
        };
        let mut errors = 0;
        let prepare_error = prepared.err();
        for (seed, planned) in &plans {
            for q in planned {
                let start = Instant::now();
                let answer = if prepare_error.is_some() {
                    Err(())
                } else {
                    guarded(|| method.search(&q.text))
                };
                let micros = if options.no_timings {
                    0
                } else {
                    start.elapsed().as_micros() as u64
                };
                let failed = answer.is_err();
                errors += usize::from(failed);
                let results = answer.unwrap_or_default();
                let (ranks, gain) = score_query(&keys, q, &results);
                let first_shown = if gain < 1.0 {
                    first_shown(library, q.section, &results)
                } else {
                    String::new()
                };
                rows.push(Row {
                    seed: *seed,
                    method: name.clone(),
                    section: q.section,
                    target: q.target_name.clone(),
                    query_type: q.query_type,
                    weight: q.weight,
                    query: q.text.clone(),
                    ranks,
                    gain,
                    artists_shown: results.artists.len(),
                    albums_shown: results.albums.len(),
                    tracks_shown: results.tracks.len(),
                    micros,
                    first_shown,
                    failed,
                });
            }
        }
        infos.push(MethodInfo {
            name,
            prepare_micros,
            footprint: method.footprint(),
            errors,
            prepare_error,
        });
    }
    Evaluation {
        rows,
        methods: infos,
        options: options.clone(),
    }
}
