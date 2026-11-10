//! Integration tests on a small inline library.

use tape_search_eval::eval::{self, Options};
use tape_search_eval::library::{ItemId, Library};
use tape_search_eval::methods::{self, Footprint, Method, Results};
use tape_search_eval::queries::Counts;
use tape_search_eval::{Config, execute};

const LIBRARY: &str = "title\tartist\talbum\talbum_artist\ttrack\tdisc\tyear
Angel Echoes\tFour Tet\tThere Is Love in You\t\t1\t1\t2010
Love Cry\tFour Tet\tThere Is Love in You\t\t2\t1\t2010
Tether\tCHVRCHES\tThe Bones of What You Believe\t\t1\t1\t2013
Skttrbrain (Four Tet RMX)\tRadiohead\tTKOL RMX 1234567\t\t1\t1\t2011
Quartet in G\tTana Quartet\tStrings\t\t1\t1\t2020
Creep\tRadiohead\tPablo Honey\t\t2\t1\t1993
Redhead Girl\tSome Band\tGirls\t\t1\t1\t2000
Hyperballad\tBj\u{f6}rk\tPost\t\t5\t1\t1995
Don't Stop\tAC/DC\tHighway\tVarious Artists\t1\t1\t1979
";

fn library() -> Library {
    Library::from_tsv("small", LIBRARY).unwrap()
}

fn search(name: &str, library: &Library, query: &str) -> Results {
    let mut method = methods::select(&[name.to_owned()]).unwrap().pop().unwrap();
    method.prepare(library).unwrap();
    method.search(query)
}

fn titles(library: &Library, ids: &[ItemId]) -> Vec<String> {
    ids.iter()
        .map(|i| library.tracks[*i].title.clone())
        .collect()
}

fn artists(library: &Library, ids: &[ItemId]) -> Vec<String> {
    ids.iter().map(|i| library.artists[*i].clone()).collect()
}

#[cfg(feature = "turso")]
#[test]
fn trigram_through_the_database_finds_the_same_as_in_memory() {
    let lib = library();
    for query in ["tet", "radohead", "bjork", "acdc", "four tet", "zzzzqq"] {
        assert_eq!(
            search("trigram", &lib, query),
            search("turso-trigram-rerank", &lib, query),
            "{query}"
        );
    }
}

#[cfg(feature = "turso")]
#[test]
fn one_track_index_gives_every_section() {
    let lib = library();
    for name in [
        "turso-trigram-bm25-one-index",
        "turso-trigram-cut50-one-index",
    ] {
        let tet = search(name, &lib, "tet");
        assert_eq!(artists(&lib, &tet.artists)[0], "Four Tet", "{name}");
        assert_eq!(titles(&lib, &tet.tracks)[0], "Tether", "{name}");
        let typo = search(name, &lib, "radohead");
        assert_eq!(artists(&lib, &typo.artists)[0], "Radiohead", "{name}");
        let accent = search(name, &lib, "bjork");
        assert_eq!(artists(&lib, &accent.artists)[0], "Bj\u{f6}rk", "{name}");
        let album = search(name, &lib, "pablo honey");
        assert_eq!(lib.albums[album.albums[0]].title, "Pablo Honey", "{name}");
        // The artist of a compilation is found under the album artist as well.
        let credit = search(name, &lib, "various artists");
        assert_eq!(
            artists(&lib, &credit.artists)[0],
            "Various Artists",
            "{name}"
        );
    }
}

fn tet_example(name: &str) {
    let lib = library();
    let r = search(name, &lib, "tet");
    assert_eq!(artists(&lib, &r.artists), ["Four Tet"], "{name}");
    assert_eq!(
        titles(&lib, &r.tracks),
        [
            "Tether",
            "Skttrbrain (Four Tet RMX)",
            "Angel Echoes",
            "Love Cry"
        ],
        "{name}: Tether first (title starts with it), then the title with the word, then Four Tet's others"
    );
    assert!(r.albums.is_empty(), "{name}");
    assert!(
        !titles(&lib, &r.tracks)
            .iter()
            .any(|t| t.contains("Quartet")),
        "{name}"
    );
}

#[test]
fn tet_finds_four_tet_and_not_quartet() {
    for name in [
        "prefix",
        "prefix-typo",
        "prefix-typo-anyletter",
        "prefix-typo-always",
        "prefix-ascii",
    ] {
        tet_example(name);
    }
}

#[cfg(feature = "turso")]
#[test]
fn tet_on_turso_prefix() {
    tet_example("turso-fts-prefix");
}

#[test]
fn typo_ranks_the_closest_word_first() {
    let lib = library();
    for name in ["prefix-typo", "prefix-typo-always", "prefix-typo-anyletter"] {
        let r = search(name, &lib, "radohead");
        let t = titles(&lib, &r.tracks);
        let pos = |title: &str| t.iter().position(|x| x == title);
        assert_eq!(artists(&lib, &r.artists), ["Radiohead"], "{name}");
        assert!(
            pos("Creep").unwrap() < pos("Redhead Girl").unwrap_or(usize::MAX),
            "{name}: {t:?}"
        );
        assert!(
            pos("Skttrbrain (Four Tet RMX)").unwrap() < pos("Redhead Girl").unwrap_or(usize::MAX),
            "{name}: {t:?}"
        );
    }
    // Plain prefix does not correct anything.
    assert!(search("prefix", &lib, "radohead").is_empty());
}

#[test]
fn typo_fallback_only_when_nothing_is_found() {
    let lib = library();
    let r = search("prefix-typo", &lib, "creep");
    assert_eq!(titles(&lib, &r.tracks), ["Creep"]);
    let always = search("prefix-typo-always", &lib, "creep");
    assert_eq!(always.tracks[0], r.tracks[0]);
}

#[test]
fn accents_apostrophes_and_punctuation() {
    let lib = library();
    assert_eq!(
        artists(&lib, &search("prefix", &lib, "bjork").artists),
        ["Bj\u{f6}rk"]
    );
    assert_eq!(
        titles(&lib, &search("prefix", &lib, "dont stop").tracks),
        ["Don't Stop"]
    );
    assert_eq!(
        artists(&lib, &search("prefix", &lib, "ac dc").artists),
        ["AC/DC"]
    );
    // `like` does neither.
    assert!(search("like", &lib, "bjork").is_empty());
    assert!(search("like", &lib, "dont stop").is_empty());
    assert_eq!(
        titles(&lib, &search("like", &lib, "  CREEP ").tracks),
        ["Creep"]
    );
    // The album artist is an artist, even with no track of its own.
    assert_eq!(
        artists(&lib, &search("prefix", &lib, "various").artists),
        ["Various Artists"]
    );
}

#[test]
fn fuzzy_methods_find_something() {
    let lib = library();
    for name in ["nucleo", "prefix-nucleo", "trigram"] {
        let r = search(name, &lib, "radiohead");
        assert!(
            r.artists.iter().any(|i| lib.artists[*i] == "Radiohead"),
            "{name}"
        );
    }
    assert!(search("nucleo", &lib, "").is_empty());
    assert!(search("trigram", &lib, "!!!").is_empty());
}

#[cfg(feature = "turso")]
#[test]
fn turso_prefix_equals_prefix() {
    let lib = library();
    for q in [
        "tet",
        "four t",
        "rad",
        "radohead",
        "creep",
        "bjork",
        "dont",
        "ac dc",
        "various",
        "the",
        "t",
        "e",
        "pablo honey",
        "honey radiohead",
        "xyz",
        "",
        "!!!",
        "quartet",
        "post bjork",
        "girl red",
    ] {
        assert_eq!(
            search("turso-fts-prefix", &lib, q),
            search("prefix", &lib, q),
            "query {q:?}"
        );
    }
}

#[cfg(feature = "turso")]
#[test]
fn turso_methods_survive_odd_queries() {
    let lib = library();
    for name in ["turso-fts-default", "turso-fts-ngram", "turso-fts-prefix"] {
        let mut m = methods::select(&[name.to_owned()]).unwrap().pop().unwrap();
        m.prepare(&lib).unwrap();
        for q in [
            "tet",
            "a",
            "x",
            "\"quoted\"",
            "AND OR NOT",
            "a:b",
            "(",
            "'",
            "宇多田",
            "Bjork",
            "e.t.",
        ] {
            let _ = m.search(q);
        }
        assert!(m.footprint().bytes > 0);
    }
}

#[test]
fn registry_names_are_unique_and_complete() {
    let names: Vec<String> = methods::all().iter().map(|m| m.name()).collect();
    let mut sorted = names.clone();
    sorted.sort();
    sorted.dedup();
    assert_eq!(sorted.len(), names.len());
    for expected in [
        "like",
        "prefix",
        "prefix-typo",
        "prefix-typo-anyletter",
        "prefix-typo-always",
        "nucleo",
        "prefix-nucleo",
        "trigram",
    ] {
        assert!(names.iter().any(|n| n == expected), "missing {expected}");
    }
    #[cfg(feature = "turso")]
    for expected in ["turso-fts-default", "turso-fts-ngram", "turso-fts-prefix"] {
        assert!(names.iter().any(|n| n == expected), "missing {expected}");
    }
    assert!(methods::select(&["nope".to_owned()]).is_err());
    assert_eq!(
        methods::select(&["like".to_owned(), "prefix".to_owned()])
            .unwrap()
            .len(),
        2
    );
}

/// Panics on one query, answers nothing otherwise.
struct Panicky;

impl Method for Panicky {
    fn name(&self) -> String {
        "panicky".to_owned()
    }
    fn prepare(&mut self, _: &Library) -> Result<(), String> {
        Ok(())
    }
    fn search(&mut self, _: &str) -> Results {
        panic!("boom");
    }
    fn footprint(&self) -> Footprint {
        Footprint::default()
    }
}

fn options(tracks: usize, albums: usize, artists: usize) -> Options {
    Options {
        seeds: vec![1],
        counts: Counts {
            tracks,
            albums,
            artists,
            absent: 0,
        },
        no_timings: true,
    }
}

#[test]
fn a_panic_counts_as_an_empty_result_and_does_not_stop_the_run() {
    let lib = library();
    let mut methods: Vec<Box<dyn Method>> = vec![
        Box::new(Panicky),
        methods::select(&["prefix".to_owned()])
            .unwrap()
            .pop()
            .unwrap(),
    ];
    let ev = eval::run(&lib, &[], &mut methods, &options(3, 2, 2));
    let panicky = &ev.methods[0];
    assert!(panicky.errors > 0);
    assert!(
        ev.rows
            .iter()
            .filter(|r| r.method == "panicky")
            .all(|r| r.failed && r.gain == 0.0)
    );
    assert!(
        ev.rows
            .iter()
            .filter(|r| r.method == "prefix")
            .all(|r| !r.failed)
    );
    assert_eq!(ev.methods[1].errors, 0);
}

#[test]
fn same_named_tracks_do_not_fail_an_exact_query() {
    let mut tsv = String::from("title\tartist\talbum\n");
    for i in 0..12 {
        tsv.push_str(&format!("Intro\tArtist {i}\tAlbum {i}\n"));
    }
    let lib = Library::from_tsv("dups", &tsv).unwrap();
    let mut methods = methods::select(&["prefix".to_owned()]).unwrap();
    let ev = eval::run(&lib, &[], &mut methods, &options(12, 0, 0));
    let exact: Vec<_> = ev.rows.iter().filter(|r| r.query_type == "exact").collect();
    assert_eq!(exact.len(), 12);
    // The raw ranks spread over 0..12, the adjusted ones do not.
    assert!(exact.iter().any(|r| r.ranks.raw.unwrap() >= 5));
    assert!(
        exact
            .iter()
            .all(|r| r.ranks.adjusted == Some(0) && r.gain == 1.0)
    );
}

fn temp_dir(name: &str) -> std::path::PathBuf {
    let dir = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join(name);
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn run_to(dir: &std::path::Path, out: &str, methods: &[&str]) -> (String, String) {
    let lib_path = dir.join("small.tsv");
    std::fs::write(&lib_path, LIBRARY).unwrap();
    let absent_path = dir.join("absent.tsv");
    std::fs::write(
        &absent_path,
        "kind\tname\nartist\tOasis\ntrack\tWonderwall\nartist\tFour Tet\n",
    )
    .unwrap();
    let mut config = Config::defaults();
    config.library = lib_path;
    config.absent = Some(absent_path);
    config.seeds = vec![1, 2];
    config.tracks = 5;
    config.albums = 3;
    config.artists = 3;
    config.absent_count = 5;
    config.no_timings = true;
    config.methods = methods.iter().map(|s| (*s).to_owned()).collect();
    config.out = dir.join(out);
    let outcome = execute(&config).unwrap();
    (
        std::fs::read_to_string(outcome.csv_path).unwrap(),
        std::fs::read_to_string(outcome.report_path).unwrap(),
    )
}

#[test]
fn two_runs_give_the_same_results() {
    let dir = temp_dir("determinism");
    let (a, report) = run_to(&dir, "a", &[]);
    let (b, _) = run_to(&dir, "b", &[]);
    assert_eq!(a, b);
    assert!(a.lines().count() > 100);
    assert!(report.contains("## Best method"));
    // Method order on the command line does not change the answers.
    let (c, _) = run_to(&dir, "c", &["trigram", "like"]);
    let rows = |csv: &str, m: &str| {
        csv.lines()
            .filter(|l| l.contains(&format!(",\"{m}\",")))
            .map(str::to_owned)
            .collect::<Vec<_>>()
    };
    assert_eq!(rows(&a, "like"), rows(&c, "like"));
    assert_eq!(rows(&a, "trigram"), rows(&c, "trigram"));
    // Absent names that are in the library are never asked.
    assert!(!a.contains("\"Four Tet\",\"absent\""));
    assert!(a.contains("\"absent\""));
}

#[test]
fn csv_has_the_documented_columns() {
    let dir = temp_dir("columns");
    let (csv, _) = run_to(&dir, "out", &["prefix"]);
    let header = csv.lines().next().unwrap();
    assert_eq!(
        header,
        "seed,method,section,target,query_type,weight,query,raw_rank,adjusted_rank,display_rank,gain,\
         artists_shown,albums_shown,tracks_shown,micros,first_shown,failed"
    );
    let exact = csv.lines().find(|l| l.contains("\"exact\"")).unwrap();
    assert!(exact.contains(",10,"));
}
