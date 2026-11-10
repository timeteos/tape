//! Trigram search with Turso's FTS as the matcher: can a database feature do
//! what `trigram` does in memory?
//!
//! Folded columns hold each word padded like the in-memory trigrams
//! (`four tet` -> `  four   tet `), indexed by the ngram tokenizer with
//! `min_gram = max_gram = 3`. That tokenizer keeps spaces, so `  f` and ` fo`
//! mark the start of a word. A query is its trigrams, ORed: any item sharing one
//! trigram matches. The name column weighs twice the credit.
//!
//! - `Bm25`: the database's order and nothing else.
//! - `Cut(p)`: the same, dropping hits under `p`% of the best score. BM25 has no
//!   absolute scale and the query syntax has no "at least n of these terms", so
//!   this is the only filter possible on the score alone.
//! - `Containment`: the database finds candidates, Rust applies the threshold
//!   and the order of `trigram` on the returned text.
//!
//! Two shapes. Three indexes: one table each for tracks, albums and artists.
//! One index (`one_index`): FTS on `tracks` only, the design that fits albums
//! and artists being views (a view cannot be indexed). Their sections query the
//! relevant columns of the track index, then keep the best score per album or
//! artist.

use super::rank::Order;
use super::trigram::{self, Doc, Scored, THRESHOLD_PERMILLE};
use super::turso::{dir_bytes, lit};
use super::{Footprint, Method, Results};
use crate::library::Library;
use crate::text::{FoldedWords, Tokenizer};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Rank {
    Bm25,
    /// Keep hits at this percentage of the best score or above.
    Cut(u32),
    Containment,
}

/// Hits read per section when the database's order decides.
const TOP: usize = 200;
/// Track hits read to derive an artist or album section (one index): several
/// tracks of the same artist take one row each.
const TOP_GROUPED: usize = 2000;

const TRACK_COLUMNS: &str = "title, artist, album, credit";

/// For the one-index shape: which artist and album each track belongs to.
#[derive(Default)]
struct Owners {
    artist: Vec<Option<usize>>,
    credit: Vec<Option<usize>>,
    album: Vec<Option<usize>>,
}

pub struct TursoTrigram {
    rank: Rank,
    one_index: bool,
    owners: Owners,
    order: Option<Order>,
    runtime: Option<tokio::runtime::Runtime>,
    db: Option<turso::Database>,
    conn: Option<turso::Connection>,
    dir: Option<PathBuf>,
}

static COUNTER: AtomicUsize = AtomicUsize::new(0);

impl TursoTrigram {
    pub fn new(rank: Rank) -> Self {
        TursoTrigram {
            rank,
            one_index: false,
            owners: Owners::default(),
            order: None,
            runtime: None,
            db: None,
            conn: None,
            dir: None,
        }
    }

    pub fn one_index(rank: Rank) -> Self {
        let mut method = Self::new(rank);
        method.one_index = true;
        method
    }
}

/// `four tet` -> `  four   tet `.
fn indexed(text: &str) -> String {
    FoldedWords
        .words(text)
        .iter()
        .map(|w| format!("  {w} "))
        .collect()
}

/// Distinct trigrams of the words, padded at the start.
fn grams(words: &[String]) -> Vec<String> {
    let mut grams: Vec<String> = Vec::new();
    for w in words {
        let chars: Vec<char> = "  ".chars().chain(w.chars()).collect();
        for gram in chars.windows(3) {
            grams.push(gram.iter().collect());
        }
    }
    grams.sort_unstable();
    grams.dedup();
    grams
}

/// `"  f" OR " fo" OR "fou"`. Words hold letters and digits only, so no syntax
/// can get through.
fn any_gram(grams: &[String]) -> String {
    grams
        .iter()
        .map(|g| format!("\"{g}\""))
        .collect::<Vec<_>>()
        .join(" OR ")
}

/// The same, restricted to columns, each with its boost:
/// `album:"  f"^2 OR credit:"  f" OR ...`.
fn any_gram_in(grams: &[String], columns: &[(&str, u32)]) -> String {
    let mut terms = Vec::new();
    for g in grams {
        for (column, boost) in columns {
            terms.push(format!("{column}:\"{g}\"^{boost}"));
        }
    }
    terms.join(" OR ")
}

struct Row {
    id: usize,
    score: f64,
    name: String,
    extra: String,
}

impl TursoTrigram {
    async fn load(&mut self, library: &Library, path: &str) -> Result<(), String> {
        let db = turso::Builder::new_local(path)
            .experimental_index_method(true)
            .build()
            .await
            .map_err(|e| e.to_string())?;
        let conn = db.connect().map_err(|e| e.to_string())?;
        let run = |sql: String| {
            let conn = conn.clone();
            async move {
                conn.execute(&sql, ())
                    .await
                    .map(|_| ())
                    .map_err(|e| format!("{e}: {sql:.120}"))
            }
        };
        const GRAMS: &str = "tokenizer = 'ngram', min_gram = 3, max_gram = 3";
        if self.one_index {
            run(format!(
                "CREATE TABLE tracks (id INTEGER PRIMARY KEY, {TRACK_COLUMNS})"
            ))
            .await?;
            run("BEGIN".into()).await?;
            for (id, t) in library.tracks.iter().enumerate() {
                run(format!(
                    "INSERT INTO tracks VALUES ({id}, {}, {}, {}, {})",
                    lit(&indexed(&t.title)),
                    lit(&indexed(&t.artist)),
                    lit(&indexed(&t.album)),
                    lit(&indexed(Library::album_credit(t))),
                ))
                .await?;
            }
            run("COMMIT".into()).await?;
            run(format!(
                "CREATE INDEX fts_tracks ON tracks USING fts ({TRACK_COLUMNS}) WITH ({GRAMS}, weights = 'title=2.0')"
            ))
            .await?;
        } else {
            for table in ["tracks", "albums", "artists"] {
                run(format!(
                    "CREATE TABLE {table} (id INTEGER PRIMARY KEY, name TEXT, extra TEXT)"
                ))
                .await?;
            }
            run("BEGIN".into()).await?;
            let insert = async |table: &str, id: usize, name: &str, extra: String| {
                run(format!(
                    "INSERT INTO {table} VALUES ({id}, {}, {})",
                    lit(&indexed(name)),
                    lit(&indexed(&extra))
                ))
                .await
            };
            for (id, t) in library.tracks.iter().enumerate() {
                insert("tracks", id, &t.title, format!("{} {}", t.artist, t.album)).await?;
            }
            for (id, a) in library.albums.iter().enumerate() {
                insert("albums", id, &a.title, a.artist.clone()).await?;
            }
            for (id, a) in library.artists.iter().enumerate() {
                insert("artists", id, a, String::new()).await?;
            }
            run("COMMIT".into()).await?;
            for table in ["tracks", "albums", "artists"] {
                run(format!(
                    "CREATE INDEX fts_{table} ON {table} USING fts (name, extra) WITH ({GRAMS}, weights = 'name=2.0,extra=1.0')"
                ))
                .await?;
            }
        }
        self.db = Some(db);
        self.conn = Some(conn);
        Ok(())
    }

    /// `columns`: the indexed columns. `text`: read the two text columns back.
    async fn rows(
        &self,
        table: &str,
        columns: &str,
        query: &str,
        limit: usize,
        text: bool,
    ) -> Result<Vec<Row>, String> {
        let conn = self.conn.as_ref().ok_or("not prepared")?;
        let q = lit(query);
        let read = if text { ", name, extra" } else { "" };
        let sql = format!(
            "SELECT id, fts_score({columns}, {q}) AS score{read} FROM {table} \
             WHERE fts_match({columns}, {q}) ORDER BY score DESC, id LIMIT {limit}"
        );
        let mut rows = conn
            .query(&sql, ())
            .await
            .map_err(|e| format!("{e}: {sql:.200}"))?;
        let mut out = Vec::new();
        while let Some(row) = rows.next().await.map_err(|e| e.to_string())? {
            let string = |i| match row.get_value(i) {
                Ok(turso::Value::Text(s)) if text => s,
                _ => String::new(),
            };
            let id = match row.get_value(0) {
                Ok(turso::Value::Integer(i)) => i as usize,
                _ => continue,
            };
            let score = match row.get_value(1) {
                Ok(turso::Value::Real(r)) => r,
                _ => 0.0,
            };
            out.push(Row {
                id,
                score,
                name: string(2),
                extra: string(3),
            });
        }
        Ok(out)
    }

    fn arrange(&self, rows: Vec<Row>, query: &[trigram::Trigram], tie: &[u32]) -> Vec<usize> {
        if self.rank == Rank::Containment {
            let mut scored: Vec<Scored> = rows
                .iter()
                .filter_map(|r| {
                    let doc = Doc::new(&r.name, &[&r.extra]);
                    trigram::score_doc(&doc, query, THRESHOLD_PERMILLE, tie[r.id], r.id)
                })
                .collect();
            scored.sort_unstable();
            return scored.into_iter().map(|(_, _, i)| i).collect();
        }
        let mut rows = rows;
        // The database does not order equal scores; the benchmark must be
        // deterministic.
        rows.sort_by(|a, b| b.score.total_cmp(&a.score).then(tie[a.id].cmp(&tie[b.id])));
        let floor = match self.rank {
            Rank::Cut(p) => rows.first().map_or(0.0, |r| r.score) * f64::from(p) / 100.0,
            _ => f64::NEG_INFINITY,
        };
        rows.into_iter()
            .take_while(|r| r.score >= floor)
            .map(|r| r.id)
            .collect()
    }

    /// Track hits turned into their owners, each with its best score.
    fn grouped(hits: &[(Vec<Row>, &[Option<usize>])]) -> Vec<Row> {
        let mut best: HashMap<usize, f64> = HashMap::new();
        for (rows, owner) in hits {
            for r in rows {
                if let Some(id) = owner[r.id] {
                    let at = best.entry(id).or_insert(r.score);
                    *at = at.max(r.score);
                }
            }
        }
        best.into_iter()
            .map(|(id, score)| Row {
                id,
                score,
                name: String::new(),
                extra: String::new(),
            })
            .collect()
    }

    fn search_three(&self, grams: &[String], query: &[trigram::Trigram]) -> Results {
        let runtime = self.runtime.as_ref().expect("prepare first");
        let order = self.order.as_ref().expect("prepare first");
        let sql_query = any_gram(grams);
        // Containment must see every candidate; the others only the best ones.
        let (limit, text) = if self.rank == Rank::Containment {
            (100_000, true)
        } else {
            (TOP, false)
        };
        let read = |table: &str| {
            let rows = self.rows(table, "name, extra", &sql_query, limit, text);
            runtime.block_on(rows).unwrap_or_else(|e| panic!("{e}"))
        };
        Results {
            artists: self.arrange(read("artists"), query, &order.artists),
            albums: self.arrange(read("albums"), query, &order.albums),
            tracks: self.arrange(read("tracks"), query, &order.tracks),
        }
    }

    fn search_one(&self, grams: &[String], query: &[trigram::Trigram]) -> Results {
        let runtime = self.runtime.as_ref().expect("prepare first");
        let order = self.order.as_ref().expect("prepare first");
        let read = |q: String, limit: usize| {
            let rows = self.rows("tracks", TRACK_COLUMNS, &q, limit, false);
            runtime.block_on(rows).unwrap_or_else(|e| panic!("{e}"))
        };
        let tracks = read(any_gram(grams), TOP);
        let by_artist = read(any_gram_in(grams, &[("artist", 1)]), TOP_GROUPED);
        let by_credit = read(any_gram_in(grams, &[("credit", 1)]), TOP_GROUPED);
        let by_album = read(
            any_gram_in(grams, &[("album", 2), ("credit", 1)]),
            TOP_GROUPED,
        );
        let artists = Self::grouped(&[
            (by_artist, &self.owners.artist),
            (by_credit, &self.owners.credit),
        ]);
        let albums = Self::grouped(&[(by_album, &self.owners.album)]);
        Results {
            artists: self.arrange(artists, query, &order.artists),
            albums: self.arrange(albums, query, &order.albums),
            tracks: self.arrange(tracks, query, &order.tracks),
        }
    }
}

impl Method for TursoTrigram {
    fn name(&self) -> String {
        let base = match self.rank {
            Rank::Bm25 => "turso-trigram-bm25".to_owned(),
            Rank::Cut(p) => format!("turso-trigram-cut{p}"),
            Rank::Containment => "turso-trigram-rerank".to_owned(),
        };
        if self.one_index {
            format!("{base}-one-index")
        } else {
            base
        }
    }

    fn prepare(&mut self, library: &Library) -> Result<(), String> {
        let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("target")
            .join("turso-eval")
            .join(format!(
                "tri-{}-{}",
                std::process::id(),
                COUNTER.fetch_add(1, Ordering::Relaxed)
            ));
        std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        let path = dir.join("search.db").to_string_lossy().into_owned();
        self.dir = Some(dir);
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .map_err(|e| e.to_string())?;
        runtime.block_on(self.load(library, &path))?;
        self.runtime = Some(runtime);
        self.order = Some(Order::new(library));
        if self.one_index {
            let artist_ids: HashMap<&str, usize> = library
                .artists
                .iter()
                .enumerate()
                .map(|(i, a)| (a.as_str(), i))
                .collect();
            let album_ids: HashMap<(&str, &str), usize> = library
                .albums
                .iter()
                .enumerate()
                .map(|(i, a)| ((a.title.as_str(), a.artist.as_str()), i))
                .collect();
            for t in &library.tracks {
                let credit = Library::album_credit(t);
                self.owners
                    .artist
                    .push(artist_ids.get(t.artist.as_str()).copied());
                self.owners.credit.push(artist_ids.get(credit).copied());
                self.owners
                    .album
                    .push(album_ids.get(&(t.album.as_str(), credit)).copied());
            }
        }
        Ok(())
    }

    fn search(&mut self, query: &str) -> Results {
        let words = FoldedWords.words(query);
        if words.is_empty() {
            return Results::default();
        }
        let sql_grams = grams(&words);
        let packed = trigram::trigrams(&words, false);
        if self.one_index {
            self.search_one(&sql_grams, &packed)
        } else {
            self.search_three(&sql_grams, &packed)
        }
    }

    fn footprint(&self) -> Footprint {
        Footprint {
            bytes: self.dir.as_deref().map_or(0, dir_bytes),
            kind: "disk",
        }
    }
}

impl Drop for TursoTrigram {
    fn drop(&mut self) {
        self.conn = None;
        self.db = None;
        self.runtime = None;
        if let Some(dir) = &self.dir {
            let _ = std::fs::remove_dir_all(dir);
        }
    }
}
