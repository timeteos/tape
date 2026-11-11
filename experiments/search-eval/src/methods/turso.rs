//! Full text search on a real Turso database (pre-release, see Cargo.toml),
//! in a temporary folder under `target/`. Three designs:
//! - `Default`: the default tokenizer over the names, words ANDed, the query
//!   sanitized to plain words. Whole words only: Turso's FTS has no prefix
//!   queries (`word*` is ignored).
//! - `Ngram`: the ngram tokenizer (2 to 3 letters), for typos and inside words.
//! - `Prefix`: stored folded prefixes of every word (`four` -> `f fo fou
//!   four`) and the whitespace tokenizer, so that a whole-word match is a
//!   prefix match.
//!
//! The index is created after loading: inserting into a live index costs
//! about 2 ms per row. Matching is done by the database, ranking in Rust with
//! the rules of the other word-based methods.

use super::rank::{Corpus, Hit, Query, Typos};
use super::{Footprint, Method, Results};
use crate::library::Library;
use crate::text::{FoldedWords, Tokenizer};
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Flavor {
    Default,
    Ngram,
    Prefix,
}

/// Longest word stored as prefixes.
const PREFIX_CAP: usize = 30;

pub struct TursoFts {
    flavor: Flavor,
    corpus: Option<Corpus>,
    runtime: Option<tokio::runtime::Runtime>,
    db: Option<turso::Database>,
    conn: Option<turso::Connection>,
    dir: Option<PathBuf>,
}

static COUNTER: AtomicUsize = AtomicUsize::new(0);

impl TursoFts {
    pub fn new(flavor: Flavor) -> Self {
        TursoFts {
            flavor,
            corpus: None,
            runtime: None,
            db: None,
            conn: None,
            dir: None,
        }
    }
}

pub(super) fn lit(s: &str) -> String {
    format!("'{}'", s.replace('\'', "''"))
}

/// `four tet` becomes `f fo fou four t te tet`.
fn prefixes(text: &str) -> String {
    let mut out = String::new();
    for word in FoldedWords.words(text) {
        let mut at = String::new();
        for c in word.chars().take(PREFIX_CAP) {
            at.push(c);
            out.push_str(&at);
            out.push(' ');
        }
    }
    out
}

/// Plain lower case words, nothing else: no syntax can get through.
fn sanitized(query: &str) -> Vec<String> {
    query
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(str::to_lowercase)
        .collect()
}

/// `(a:w OR b:w) AND (a:w2 OR b:w2)`
fn all_words(words: &[String], fields: &[&str]) -> String {
    words
        .iter()
        .map(|w| {
            format!(
                "({})",
                fields
                    .iter()
                    .map(|f| format!("{f}:{w}"))
                    .collect::<Vec<_>>()
                    .join(" OR ")
            )
        })
        .collect::<Vec<_>>()
        .join(" AND ")
}

fn any_word(words: &[String], field: &str) -> String {
    format!(
        "({})",
        words
            .iter()
            .map(|w| format!("{field}:{w}"))
            .collect::<Vec<_>>()
            .join(" OR ")
    )
}

pub(super) fn dir_bytes(dir: &std::path::Path) -> u64 {
    std::fs::read_dir(dir)
        .map(|entries| {
            entries
                .filter_map(Result::ok)
                .filter_map(|e| e.metadata().ok())
                .map(|m| m.len())
                .sum()
        })
        .unwrap_or(0)
}

impl TursoFts {
    fn tokenizer(&self) -> &'static str {
        match self.flavor {
            Flavor::Default => "default",
            Flavor::Ngram => "ngram",
            Flavor::Prefix => "whitespace",
        }
    }

    async fn load(&mut self, library: &Library, path: &str) -> Result<(), String> {
        let db = turso::Builder::new_local(path)
            .experimental_index_method(true)
            .build()
            .await
            .map_err(|e| e.to_string())?;
        let conn = db.connect().map_err(|e| e.to_string())?;
        let prefix = self.flavor == Flavor::Prefix;
        // Prefix flavor indexes the folded prefix columns, the others the names.
        let col = |name: &str| {
            if prefix {
                format!("p_{name}")
            } else {
                name.to_owned()
            }
        };
        let run = |sql: String| {
            let conn = conn.clone();
            async move {
                conn.execute(&sql, ())
                    .await
                    .map(|_| ())
                    .map_err(|e| format!("{e}: {sql:.120}"))
            }
        };
        run("CREATE TABLE tracks (id INTEGER PRIMARY KEY, title TEXT, artist TEXT, album TEXT, p_title TEXT, p_artist TEXT, p_album TEXT)".into()).await?;
        run("CREATE TABLE albums (id INTEGER PRIMARY KEY, title TEXT, artist TEXT, p_title TEXT, p_artist TEXT)".into()).await?;
        run("CREATE TABLE artists (id INTEGER PRIMARY KEY, name TEXT, p_name TEXT)".into()).await?;
        run("BEGIN".into()).await?;
        for (id, t) in library.tracks.iter().enumerate() {
            let p = |s: &str| if prefix { prefixes(s) } else { String::new() };
            run(format!(
                "INSERT INTO tracks VALUES ({id}, {}, {}, {}, {}, {}, {})",
                lit(&t.title),
                lit(&t.artist),
                lit(&t.album),
                lit(&p(&t.title)),
                lit(&p(&t.artist)),
                lit(&p(&t.album))
            ))
            .await?;
        }
        for (id, a) in library.albums.iter().enumerate() {
            let p = |s: &str| if prefix { prefixes(s) } else { String::new() };
            run(format!(
                "INSERT INTO albums VALUES ({id}, {}, {}, {}, {})",
                lit(&a.title),
                lit(&a.artist),
                lit(&p(&a.title)),
                lit(&p(&a.artist))
            ))
            .await?;
        }
        for (id, a) in library.artists.iter().enumerate() {
            let p = if prefix { prefixes(a) } else { String::new() };
            run(format!(
                "INSERT INTO artists VALUES ({id}, {}, {})",
                lit(a),
                lit(&p)
            ))
            .await?;
        }
        run("COMMIT".into()).await?;
        let with = format!("WITH (tokenizer = '{}')", self.tokenizer());
        run(format!(
            "CREATE INDEX fts_tracks ON tracks USING fts ({}, {}, {}) {with}",
            col("title"),
            col("artist"),
            col("album")
        ))
        .await?;
        run(format!(
            "CREATE INDEX fts_albums ON albums USING fts ({}, {}) {with}",
            col("title"),
            col("artist")
        ))
        .await?;
        run(format!(
            "CREATE INDEX fts_artists ON artists USING fts ({}) {with}",
            col("name")
        ))
        .await?;
        self.db = Some(db);
        self.conn = Some(conn);
        Ok(())
    }

    async fn ids(&self, sql: &str) -> Result<Vec<usize>, String> {
        let conn = self.conn.as_ref().ok_or("not prepared")?;
        let mut found = Vec::new();
        let mut rows = conn
            .query(sql, ())
            .await
            .map_err(|e| format!("{e}: {sql:.200}"))?;
        while let Some(row) = rows.next().await.map_err(|e| e.to_string())? {
            if let Ok(turso::Value::Integer(i)) = row.get_value(0) {
                found.push(i as usize);
            }
        }
        Ok(found)
    }

    /// Ids of tracks, albums, artists the database matches.
    async fn matching(&self, query: &str) -> Result<(Vec<usize>, Vec<usize>, Vec<usize>), String> {
        let prefix = self.flavor == Flavor::Prefix;
        let words: Vec<String> = if prefix {
            FoldedWords
                .words(query)
                .into_iter()
                .map(|w| w.chars().take(PREFIX_CAP).collect())
                .collect()
        } else if self.flavor == Flavor::Ngram {
            // A word shorter than the smallest gram has no token: the database refuses the query.
            sanitized(query)
                .into_iter()
                .filter(|w| w.chars().count() >= 2)
                .collect()
        } else {
            sanitized(query)
        };
        if words.is_empty() {
            return Ok(Default::default());
        }
        let f = |name: &str| {
            if prefix {
                format!("p_{name}")
            } else {
                name.to_owned()
            }
        };
        let (title, artist, album, name) = (f("title"), f("artist"), f("album"), f("name"));
        let tracks = format!(
            "SELECT id FROM tracks WHERE fts_match({title}, {artist}, {album}, {}) LIMIT 100000",
            lit(&all_words(&words, &[&title, &artist, &album]))
        );
        let albums = format!(
            "SELECT id FROM albums WHERE fts_match({title}, {artist}, {}) LIMIT 100000",
            lit(&format!(
                "{} AND {}",
                all_words(&words, &[&title, &artist]),
                any_word(&words, &title)
            ))
        );
        let artists = format!(
            "SELECT id FROM artists WHERE fts_match({name}, {}) LIMIT 100000",
            lit(&all_words(&words, &[&name]))
        );
        Ok((
            self.ids(&tracks).await?,
            self.ids(&albums).await?,
            self.ids(&artists).await?,
        ))
    }
}

impl Method for TursoFts {
    fn name(&self) -> String {
        match self.flavor {
            Flavor::Default => "turso-fts-default",
            Flavor::Ngram => "turso-fts-ngram",
            Flavor::Prefix => "turso-fts-prefix",
        }
        .to_owned()
    }

    fn prepare(&mut self, library: &Library) -> Result<(), String> {
        let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("target")
            .join("turso-eval")
            .join(format!(
                "{}-{}",
                std::process::id(),
                COUNTER.fetch_add(1, Ordering::Relaxed)
            ));
        std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        let path = dir.join("search.db");
        self.dir = Some(dir);
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .map_err(|e| e.to_string())?;
        let path = path.to_string_lossy().into_owned();
        runtime.block_on(self.load(library, &path))?;
        self.runtime = Some(runtime);
        self.corpus = Some(Corpus::build(library, &FoldedWords));
        Ok(())
    }

    fn search(&mut self, query: &str) -> Results {
        let runtime = self.runtime.as_ref().expect("prepare first");
        let corpus = self.corpus.as_ref().expect("prepare first");
        let (tracks, albums, artists) = match runtime.block_on(self.matching(query)) {
            Ok(found) => found,
            Err(e) => panic!("{e}"),
        };
        let q = Query::new(&FoldedWords, query);
        if q.words.is_empty() {
            return Results::default();
        }
        let hits = |ids: Vec<usize>| {
            ids.into_iter()
                .map(|id| Hit { id, corrected: 0 })
                .collect::<Vec<_>>()
        };
        let costs = corpus.costs(&q, Typos::Off);
        corpus.rank(&q, &costs, hits(artists), hits(albums), hits(tracks))
    }

    fn footprint(&self) -> Footprint {
        Footprint {
            bytes: self.dir.as_deref().map_or(0, dir_bytes),
            kind: "disk",
        }
    }
}

impl Drop for TursoFts {
    fn drop(&mut self) {
        self.conn = None;
        self.db = None;
        self.runtime = None;
        if let Some(dir) = &self.dir {
            let _ = std::fs::remove_dir_all(dir);
        }
    }
}
