//! Known-item search benchmark: a library, targets drawn at random, queries
//! generated for each, every method answering all of them, weighted scoring.
//! See README.md.

pub mod eval;
pub mod library;
pub mod methods;
pub mod queries;
pub mod report;
pub mod rng;
pub mod score;
pub mod text;

use std::path::{Path, PathBuf};

pub const DEFAULT_SEEDS: [u64; 5] = [1, 2, 3, 4, 5];

#[derive(Clone, Debug)]
pub struct Config {
    pub library: PathBuf,
    /// `None`: no absent queries.
    pub absent: Option<PathBuf>,
    pub seeds: Vec<u64>,
    pub tracks: usize,
    pub albums: usize,
    pub artists: usize,
    /// Absent names sampled per seed.
    pub absent_count: usize,
    /// Method names; all when empty.
    pub methods: Vec<String>,
    pub out: PathBuf,
    pub no_timings: bool,
    pub command: String,
}

/// The crate's own folder (where `fixtures/` and `results/` live).
pub fn crate_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

impl Config {
    pub fn defaults() -> Config {
        let dir = crate_dir();
        let absent = dir.join("fixtures/absent.tsv");
        Config {
            library: dir.join("fixtures/library.tsv"),
            absent: absent.exists().then_some(absent),
            seeds: DEFAULT_SEEDS.to_vec(),
            tracks: 50,
            albums: 25,
            artists: 25,
            absent_count: 20,
            methods: Vec::new(),
            out: PathBuf::new(),
            no_timings: false,
            command: String::new(),
        }
    }
}

pub struct Outcome {
    pub evaluation: eval::Evaluation,
    pub csv_path: PathBuf,
    pub report_path: PathBuf,
    pub console: String,
}

/// A path as the report shows it: relative to the crate when inside it, under
/// `~` when inside the home folder, so a report does not depend on the checkout.
fn shown(path: &Path) -> String {
    let path = std::path::absolute(path).unwrap_or_else(|_| path.to_owned());
    if let Ok(inside) = path.strip_prefix(crate_dir()) {
        return inside.display().to_string();
    }
    if let Some(home) = std::env::var_os("HOME")
        && let Ok(inside) = path.strip_prefix(home)
    {
        return format!("~/{}", inside.display());
    }
    path.display().to_string()
}

fn git_commit() -> Option<String> {
    let out = std::process::Command::new("git")
        .args([
            "-C",
            &crate_dir().to_string_lossy(),
            "rev-parse",
            "--short",
            "HEAD",
        ])
        .output()
        .ok()?;
    out.status
        .success()
        .then(|| String::from_utf8_lossy(&out.stdout).trim().to_owned())
}

/// Load, run, write the results; return what to print.
pub fn execute(config: &Config) -> Result<Outcome, String> {
    let library = library::Library::load(&config.library)?;
    let absent = match &config.absent {
        Some(path) => library::load_absent(path)?,
        None => Vec::new(),
    };
    let usable = absent
        .iter()
        .filter(|(_, n)| library::is_absent(&library, n))
        .count();
    let mut methods = methods::select(&config.methods)?;
    if methods.is_empty() {
        return Err("no method to run".to_owned());
    }
    let options = eval::Options {
        seeds: config.seeds.clone(),
        counts: queries::Counts {
            tracks: config.tracks,
            albums: config.albums,
            artists: config.artists,
            absent: if config.absent.is_some() {
                config.absent_count
            } else {
                0
            },
        },
        no_timings: config.no_timings,
    };
    let evaluation = eval::run(&library, &absent, &mut methods, &options);
    drop(methods);

    let out = if config.out.as_os_str().is_empty() {
        crate_dir().join("results").join(&library.name)
    } else {
        config.out.clone()
    };
    std::fs::create_dir_all(&out).map_err(|e| format!("{}: {e}", out.display()))?;
    let info = report::ReportInfo {
        library_path: shown(&config.library),
        library_name: library.name.clone(),
        library_hash: library.hash.clone(),
        library_tracks: library.tracks.len(),
        library_albums: library.albums.len(),
        library_artists: library.artists.len(),
        absent_path: config.absent.as_deref().map(shown),
        absent_usable: usable,
        commit: git_commit(),
        command: match std::env::var("HOME") {
            Ok(home) if !home.is_empty() => config.command.replace(&home, "~"),
            _ => config.command.clone(),
        },
    };
    let csv_path = out.join("results.csv");
    let report_path = out.join("report.md");
    write(&csv_path, &report::csv(&evaluation))?;
    write(&report_path, &report::markdown(&evaluation, &info))?;
    let console = report::console(&evaluation);
    Ok(Outcome {
        evaluation,
        csv_path,
        report_path,
        console,
    })
}

fn write(path: &Path, text: &str) -> Result<(), String> {
    std::fs::write(path, text).map_err(|e| format!("{}: {e}", path.display()))
}

/// `--show`: what each method displays for these queries, as the UI would (the
/// first 5 of each section). No scoring.
pub fn show(config: &Config, queries: &[String]) -> Result<String, String> {
    let library = library::Library::load(&config.library)?;
    let mut methods = methods::select(&config.methods)?;
    for method in &mut methods {
        method.prepare(&library)?;
    }
    let mut out = String::new();
    for query in queries {
        out.push_str(&format!("\n>>> {query:?}\n"));
        for method in &mut methods {
            let found = method.search(query);
            out.push_str(&format!(
                "{} ({} artists, {} albums, {} tracks)\n",
                method.name(),
                found.artists.len(),
                found.albums.len(),
                found.tracks.len()
            ));
            for id in found.artists.iter().take(score::SHOWN) {
                out.push_str(&format!("  artist  {}\n", library.artists[*id]));
            }
            for id in found.albums.iter().take(score::SHOWN) {
                let album = &library.albums[*id];
                out.push_str(&format!("  album   {} - {}\n", album.title, album.artist));
            }
            for id in found.tracks.iter().take(score::SHOWN) {
                let track = &library.tracks[*id];
                out.push_str(&format!("  track   {} - {}\n", track.title, track.artist));
            }
        }
    }
    Ok(out)
}

/// `--list`: methods and query types.
pub fn list() -> String {
    let mut out = String::from("methods:\n");
    for m in methods::all() {
        out.push_str(&format!("  {}\n", m.name()));
    }
    out.push_str("query types (weight):\n");
    for t in queries::TYPES {
        out.push_str(&format!("  {:<20} {}\n", t.name, t.weight));
    }
    out.push_str(&format!(
        "  {:<20} {}\n",
        queries::ABSENT,
        queries::ABSENT_WEIGHT
    ));
    out
}
