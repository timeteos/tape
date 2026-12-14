//! Makes the copies of a folder's files as an import would, and says how
//! long it took and what was refused. The copies are deleted afterwards,
//! unless `KEEP_COPIES` is set.
//!
//! `cargo run --release -p tape-import-export --example import_folder -- <folder> <scratch> [threads]`

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Instant;

fn main() {
    let mut args = std::env::args().skip(1);
    let folder = PathBuf::from(args.next().expect("a folder"));
    let scratch = PathBuf::from(args.next().expect("a scratch folder"));
    let threads: usize = args.next().map_or(
        std::thread::available_parallelism().map_or(1, |n| n.get().saturating_sub(1).clamp(1, 16)),
        |n| n.parse().unwrap(),
    );
    std::fs::create_dir_all(&scratch).unwrap();

    let started = Instant::now();
    let sources = tape_import_export::scan(&[folder]).unwrap().sources;
    let listed = started.elapsed();

    let next = AtomicUsize::new(0);
    let bytes = AtomicUsize::new(0);
    let errors = Mutex::new(Vec::new());
    let formats = Mutex::new(HashMap::<&str, usize>::new());
    std::thread::scope(|scope| {
        for _ in 0..threads {
            scope.spawn(|| {
                loop {
                    let index = next.fetch_add(1, Ordering::Relaxed);
                    let Some(source) = sources.get(index) else {
                        break;
                    };
                    match tape_import_export::prepare(source, &scratch) {
                        Ok(prepared) => {
                            bytes.fetch_add(source.size as usize, Ordering::Relaxed);
                            *formats
                                .lock()
                                .unwrap()
                                .entry(prepared.audio.extension)
                                .or_default() += 1;
                            if std::env::var_os("KEEP_COPIES").is_none() {
                                let _ = std::fs::remove_file(prepared.audio.path);
                                if let Some(cover) = prepared.cover {
                                    let _ = std::fs::remove_file(cover.path);
                                }
                            }
                        }
                        Err(error) => errors.lock().unwrap().push((source.path.clone(), error)),
                    }
                }
            });
        }
    });
    let elapsed = started.elapsed();
    let errors = errors.into_inner().unwrap();
    println!(
        "{} files listed in {listed:?}; {} copied ({:.1} GB) in {elapsed:?} with {threads} threads: {:.0} MB/s",
        sources.len(),
        sources.len() - errors.len(),
        bytes.load(Ordering::Relaxed) as f64 / 1e9,
        bytes.load(Ordering::Relaxed) as f64 / 1e6 / elapsed.as_secs_f64(),
    );
    println!("formats: {:?}", formats.into_inner().unwrap());
    for (path, error) in errors {
        println!("refused {}: {error}", path.display());
    }
}
