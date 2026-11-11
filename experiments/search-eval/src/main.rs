//! Command line. Everything else is in the library.

use std::path::PathBuf;
use tape_search_eval::{Config, execute, list, show};

const USAGE: &str = "\
Usage: tape-search-eval [options]
  --library <file>    library TSV (default fixtures/library.tsv)
  --absent <file>     names that must find nothing (default fixtures/absent.tsv if present)
  --seeds 1,2,3       seeds (default 1,2,3,4,5)
  --tracks N          track targets per seed (default 50)
  --albums N          album targets per seed (default 25)
  --artists N         artist targets per seed (default 25)
  --absent-count N    absent names per seed (default 20)
  --methods a,b       only these methods
  --out <dir>         output folder (default results/<library name>/)
  --no-timings        write 0 for every duration, to compare runs byte for byte
  --list              list methods and query types
  --show <query>      print what each method displays, no scoring (repeatable)
";

fn parse(args: &[String], shown: &mut Vec<String>) -> Result<Option<Config>, String> {
    let mut config = Config::defaults();
    config.command = format!("tape-search-eval {}", args.join(" "));
    let mut i = 0;
    while i < args.len() {
        let (key, inline) = match args[i].split_once('=') {
            Some((k, v)) => (k.to_owned(), Some(v.to_owned())),
            None => (args[i].clone(), None),
        };
        let mut value = |name: &str| -> Result<String, String> {
            if let Some(v) = &inline {
                return Ok(v.clone());
            }
            i += 1;
            args.get(i)
                .cloned()
                .ok_or_else(|| format!("{name} needs a value"))
        };
        let number = |s: String, name: &str| {
            s.parse::<usize>()
                .map_err(|_| format!("{name}: `{s}` is not a number"))
        };
        match key.as_str() {
            "--library" => config.library = PathBuf::from(value(&key)?),
            "--absent" => config.absent = Some(PathBuf::from(value(&key)?)),
            "--seeds" => {
                let v = value(&key)?;
                config.seeds = v
                    .split(',')
                    .map(|s| {
                        s.trim()
                            .parse::<u64>()
                            .map_err(|_| format!("--seeds: `{s}` is not a number"))
                    })
                    .collect::<Result<_, _>>()?;
            }
            "--tracks" => config.tracks = number(value(&key)?, &key)?,
            "--albums" => config.albums = number(value(&key)?, &key)?,
            "--artists" => config.artists = number(value(&key)?, &key)?,
            "--absent-count" => config.absent_count = number(value(&key)?, &key)?,
            "--methods" => {
                config.methods = value(&key)?
                    .split(',')
                    .map(|s| s.trim().to_owned())
                    .filter(|s| !s.is_empty())
                    .collect();
            }
            "--out" => config.out = PathBuf::from(value(&key)?),
            "--no-timings" => config.no_timings = true,
            "--show" => shown.push(value(&key)?),
            "--list" => {
                print!("{}", list());
                return Ok(None);
            }
            "--help" | "-h" => {
                print!("{USAGE}");
                return Ok(None);
            }
            other => return Err(format!("unknown option `{other}`\n{USAGE}")),
        }
        i += 1;
    }
    Ok(Some(config))
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut shown = Vec::new();
    let config = match parse(&args, &mut shown) {
        Ok(Some(config)) => config,
        Ok(None) => return,
        Err(e) => {
            eprintln!("{e}");
            std::process::exit(2);
        }
    };
    if !shown.is_empty() {
        match show(&config, &shown) {
            Ok(text) => print!("{text}"),
            Err(e) => {
                eprintln!("error: {e}");
                std::process::exit(1);
            }
        }
        return;
    }
    // A panicking method is counted, not reported one by one.
    let default_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        if !tape_search_eval::eval::in_method() {
            default_hook(info);
        }
    }));
    match execute(&config) {
        Ok(outcome) => {
            println!("{}", outcome.console);
            println!("results: {}", outcome.csv_path.display());
            println!("report:  {}", outcome.report_path.display());
        }
        Err(e) => {
            eprintln!("error: {e}");
            std::process::exit(1);
        }
    }
}
