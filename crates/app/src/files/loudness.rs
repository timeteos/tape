//! Measuring the loudness of the audio files of this device that no tag
//! gave one for (ADR 0007, "Volume normalization"). Only on a device with an
//! importer, which can decode them.
//!
//! A pass runs when the library opens, and when nothing is left to import or
//! download after files arrived (`crate::files::arrivals`). It goes through
//! the tracks to measure by batches, keyed by track id, on a few threads of
//! its own at the lowest priority, and writes what they found by batches.

use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use tape_core::{Loudness, TrackId};
use tokio::sync::mpsc::{UnboundedReceiver, unbounded_channel};

use crate::files::importer::Importer;
use crate::state::app::AppState;
use crate::view_models::MeasuringProgress;

/// Tracks looked up at a time, and so the most waiting for a thread.
const BATCH: usize = 64;
/// Results are written at the end of each batch, and when this long has
/// passed since the last write.
const WRITE_EVERY: Duration = Duration::from_secs(10);
/// The progress is shown at most this often.
const SHOW_EVERY: Duration = Duration::from_millis(250);
/// A pass gives up after this many writes failing one after the other.
const MAX_FAILED_WRITES: usize = 3;

type Found = (TrackId, Option<Loudness>);

/// The session's measuring task: a pass, then one more each time the
/// arrivals ask for it. Runs as a session task: it ends with the library, and its threads
/// with it.
pub(crate) async fn measure_tracks(state: AppState, importer: Arc<dyn Importer>) {
    loop {
        pass(&state, &importer).await;
        state.arrivals.measure.notified().await;
    }
}

/// One pass. A track whose file cannot be found or read is skipped until the
/// next pass; the catalog is the state, so a restart goes on where this
/// stopped.
async fn pass(state: &AppState, importer: &Arc<dyn Importer>) {
    let library = &state.library;
    let Ok(total) = library.catalog.count_tracks_to_measure().await else {
        return;
    };
    if total == 0 {
        return;
    }
    log::info!("measuring the loudness of {total} tracks");
    let mut pool = Pool::start(importer);
    let mut shown = Instant::now();
    let mut written = Instant::now();
    let mut done = 0;
    let mut failed_writes = 0;
    let mut gone = false;
    let mut found: Vec<Found> = Vec::new();
    let mut after: Option<TrackId> = None;
    show(state, Some((done, total)));
    'pass: loop {
        let Ok(tracks) = library
            .catalog
            .tracks_to_measure(after.as_ref(), BATCH)
            .await
        else {
            break;
        };
        let Some((last, _)) = tracks.last() else {
            break;
        };
        after = Some(last.clone());
        let mut sent = 0;
        for (track, blob) in tracks {
            match library.files.locate(blob).await {
                Ok(Some(path)) => {
                    pool.send(track, path);
                    sent += 1;
                }
                other => {
                    // `locate` may have recorded the file missing, which the
                    // file watcher then no longer sees: the views follow.
                    gone |= matches!(other, Ok(None));
                    done += 1;
                }
            }
        }
        for _ in 0..sent {
            let Some((track, measured)) = pool.results.recv().await else {
                break 'pass;
            };
            done += 1;
            match measured {
                Ok(loudness) => found.push((track, loudness)),
                // No verdict: it is measured again at the next pass.
                Err(error) => log::debug!("measuring: {error}"),
            }
            if written.elapsed() >= WRITE_EVERY {
                write(state, &mut found, &mut failed_writes).await;
                written = Instant::now();
                if failed_writes >= MAX_FAILED_WRITES {
                    break 'pass;
                }
            }
            if shown.elapsed() >= SHOW_EVERY {
                show(state, Some((done, total)));
                shown = Instant::now();
            }
        }
        write(state, &mut found, &mut failed_writes).await;
        written = Instant::now();
        if failed_writes >= MAX_FAILED_WRITES {
            break;
        }
    }
    write(state, &mut found, &mut failed_writes).await;
    show(state, None);
    if gone {
        state.files_changed();
    }
    log::info!("measured the loudness of {done} of {total} tracks");
}

/// Writes `found`. A failure is logged and its tracks are measured again at
/// the next pass, they being still unmeasured.
async fn write(state: &AppState, found: &mut Vec<Found>, failed_writes: &mut usize) {
    // Writing nothing would count as a write that went through.
    if found.is_empty() {
        return;
    }
    match state
        .library
        .catalog
        .set_loudness(std::mem::take(found))
        .await
    {
        Ok(()) => *failed_writes = 0,
        Err(error) => {
            *failed_writes += 1;
            log::warn!("measuring: the loudness was not saved: {error}");
        }
    }
}

/// Shows the progress, `None` when the pass is over.
fn show(state: &AppState, progress: Option<(usize, usize)>) {
    state.update_status(|status| {
        // Tracks imported during the pass can make it longer than announced.
        status.measuring = progress.map(|(done, total)| MeasuringProgress {
            done,
            total: total.max(done),
        });
    });
}

type Job = (TrackId, PathBuf);

/// The threads of a pass: a quarter of the cores, at least one, each at the
/// lowest priority, so that the app and the rest of the machine come first.
/// Dropping the pool ends them: a thread measures nothing more once nobody
/// waits for its results.
struct Pool {
    jobs: std::sync::mpsc::Sender<Job>,
    results: UnboundedReceiver<(TrackId, std::io::Result<Option<Loudness>>)>,
}

impl Pool {
    fn start(importer: &Arc<dyn Importer>) -> Self {
        let workers =
            std::thread::available_parallelism().map_or(1, |cores| (cores.get() / 4).max(1));
        let (jobs, waiting) = std::sync::mpsc::channel::<Job>();
        let waiting = Arc::new(Mutex::new(waiting));
        let (found, results) = unbounded_channel();
        for _ in 0..workers {
            let (importer, waiting, found) =
                (Arc::clone(importer), Arc::clone(&waiting), found.clone());
            let spawned = std::thread::Builder::new()
                .name("measure-loudness".into())
                .spawn(move || {
                    lower_priority();
                    loop {
                        let job = waiting
                            .lock()
                            .unwrap_or_else(|poisoned| poisoned.into_inner())
                            .recv();
                        let Ok((track, path)) = job else { return };
                        if found.is_closed() {
                            return;
                        }
                        let measured = importer.measure_loudness(&path);
                        if found.send((track, measured)).is_err() {
                            return;
                        }
                    }
                });
            if let Err(error) = spawned {
                log::warn!("measuring: no thread: {error}");
            }
        }
        Self { jobs, results }
    }

    fn send(&self, track: TrackId, path: PathBuf) {
        // The threads end only once the pool is dropped.
        let _ = self.jobs.send((track, path));
    }
}

/// The lowest priority for the calling thread only: a nice value of 19 on
/// Linux (where a thread has its own), the background quality of service on
/// macOS. Elsewhere the threads keep the default priority.
fn lower_priority() {
    #[cfg(target_os = "linux")]
    // SAFETY: plain system calls, on this thread's own id.
    unsafe {
        let thread = libc::syscall(libc::SYS_gettid) as libc::id_t;
        libc::setpriority(libc::PRIO_PROCESS, thread, 19);
    }
    #[cfg(target_os = "macos")]
    // SAFETY: sets the quality of service of the calling thread.
    unsafe {
        libc::pthread_set_qos_class_self_np(libc::qos_class_t::QOS_CLASS_BACKGROUND, 0);
    }
}
