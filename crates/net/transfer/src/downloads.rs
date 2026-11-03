//! The download queue: a few workers take files one at a time, ask the
//! devices in turn, check what they got, and hand it to the store.

use std::collections::{HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};

use tape_core::ops::BlobId;
use tokio::sync::{Notify, watch};
use tokio::task::JoinHandle;

use crate::{FetchError, Fetcher, Sources, Store, Wanted};

/// Failures kept in [`DownloadState::failures`].
pub const MAX_FAILURES: usize = 20;

/// Where the current batch stands. A batch starts when files are requested
/// while nothing is being downloaded, and lasts until the queue is empty:
/// "downloading 12 of 40".
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DownloadState {
    /// Which batch this is: one more for each new batch, so that two
    /// batches with the same counts are told apart.
    pub batch: u64,
    pub waiting: usize,
    pub running: usize,
    /// Downloaded, or already here.
    pub done: usize,
    pub failed: usize,
    pub bytes_total: u64,
    /// Bytes of the files done. Counted per file, not as they arrive: a
    /// platform downloader may only report the end.
    pub bytes_done: u64,
    /// The latest failures of the batch, the most recent last.
    pub failures: Vec<Failure>,
}

impl DownloadState {
    /// Nothing waiting or running.
    pub fn is_idle(&self) -> bool {
        self.waiting == 0 && self.running == 0
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Failure {
    pub blob: BlobId,
    pub reason: String,
}

/// Downloads files on request, in the background. Stops when dropped.
pub struct Downloads {
    shared: Arc<Shared>,
    workers: Vec<JoinHandle<()>>,
}

struct Shared {
    fetcher: Arc<dyn Fetcher>,
    store: Arc<dyn Store>,
    sources: Arc<dyn Sources>,
    queue: Mutex<Queue>,
    wake: Notify,
    state: watch::Sender<DownloadState>,
}

#[derive(Default)]
struct Queue {
    waiting: VecDeque<Wanted>,
    /// Waiting or running: requesting them again adds nothing.
    pending: HashSet<BlobId>,
}

impl Downloads {
    /// Start `workers` downloads at most at once. Must be called within a
    /// Tokio runtime.
    pub fn start(
        fetcher: Arc<dyn Fetcher>,
        store: Arc<dyn Store>,
        sources: Arc<dyn Sources>,
        workers: usize,
    ) -> Self {
        let shared = Arc::new(Shared {
            fetcher,
            store,
            sources,
            queue: Mutex::new(Queue::default()),
            wake: Notify::new(),
            state: watch::Sender::new(DownloadState::default()),
        });
        let workers = (0..workers.max(1))
            .map(|_| tokio::spawn(Arc::clone(&shared).work()))
            .collect();
        Self { shared, workers }
    }

    /// Queue files to download. Those already waiting or running are not
    /// queued twice. Returns how many were queued.
    pub fn request(&self, files: impl IntoIterator<Item = Wanted>) -> usize {
        let mut queue = lock(&self.shared.queue);
        let mut added = Vec::new();
        for wanted in files {
            if queue.pending.insert(wanted.blob) {
                queue.waiting.push_back(wanted);
                added.push(wanted);
            }
        }
        if added.is_empty() {
            return 0;
        }
        self.shared.state.send_modify(|state| {
            if state.is_idle() {
                *state = DownloadState {
                    batch: state.batch + 1,
                    ..DownloadState::default()
                };
            }
            state.waiting += added.len();
            state.bytes_total += added.iter().map(|wanted| wanted.size).sum::<u64>();
        });
        drop(queue);
        for _ in &added {
            self.shared.wake.notify_one();
        }
        added.len()
    }

    /// Forget the files still waiting. Those being downloaded finish.
    pub fn cancel(&self) {
        let mut queue = lock(&self.shared.queue);
        let dropped: Vec<Wanted> = queue.waiting.drain(..).collect();
        for wanted in &dropped {
            queue.pending.remove(&wanted.blob);
        }
        self.shared.state.send_modify(|state| {
            state.waiting = 0;
            state.bytes_total -= dropped.iter().map(|wanted| wanted.size).sum::<u64>();
        });
    }

    pub fn state(&self) -> watch::Receiver<DownloadState> {
        self.shared.state.subscribe()
    }
}

impl Drop for Downloads {
    fn drop(&mut self) {
        for worker in &self.workers {
            worker.abort();
        }
    }
}

impl Shared {
    async fn work(self: Arc<Self>) {
        loop {
            let next = {
                let mut queue = lock(&self.queue);
                let next = queue.waiting.pop_front();
                if next.is_some() {
                    self.state.send_modify(|state| {
                        state.waiting -= 1;
                        state.running += 1;
                    });
                }
                next
            };
            let Some(wanted) = next else {
                // `notify_one` keeps a wake-up for a worker that is not
                // waiting yet, so a file queued just now is not missed.
                self.wake.notified().await;
                continue;
            };
            let result = self.download(&wanted).await;
            // Under the queue's lock, like queuing and taking: the file is
            // no longer pending exactly when it is no longer running.
            let mut queue = lock(&self.queue);
            queue.pending.remove(&wanted.blob);
            self.state.send_modify(|state| {
                state.running -= 1;
                match result {
                    Ok(()) => {
                        state.done += 1;
                        state.bytes_done += wanted.size;
                    }
                    Err(reason) => {
                        state.failed += 1;
                        if state.failures.len() == MAX_FAILURES {
                            state.failures.remove(0);
                        }
                        state.failures.push(Failure {
                            blob: wanted.blob,
                            reason,
                        });
                    }
                }
            });
            drop(queue);
        }
    }

    /// Ask each device in turn until one sends the right file.
    async fn download(&self, wanted: &Wanted) -> Result<(), String> {
        if self.store.has(wanted).await {
            return Ok(());
        }
        let partial = self.store.partial_path(wanted);
        // As long as the whole file or longer: finished but not taken in
        // (the app stopped), or wrong. Its extension is unknown: start over.
        if file_len(&partial)
            .await
            .is_some_and(|len| len >= wanted.size)
        {
            remove(&partial).await;
        }
        let peers = self.sources.peers();
        if peers.is_empty() {
            return Err("no other device to download from".to_owned());
        }
        let mut reason = None;
        for peer in peers {
            // A device that resumed a partial file is asked once more from
            // the start if the result is wrong: the bad bytes may be the
            // partial file's (another device's, or left from before).
            for attempt in 0..2 {
                let resumed = file_len(&partial).await.is_some_and(|len| len > 0);
                match self.fetcher.fetch(&peer, wanted.blob, &partial).await {
                    Ok(fetched) => match verify(&partial, wanted).await {
                        Ok(()) => {
                            return self.store.store(wanted, partial, fetched.extension).await;
                        }
                        Err(why) => {
                            remove(&partial).await;
                            reason = Some(format!("{peer} sent {why}"));
                            if resumed && attempt == 0 {
                                continue;
                            }
                        }
                    },
                    Err(FetchError::NotThere) => {}
                    Err(FetchError::Unreachable) => {
                        reason
                            .get_or_insert_with(|| "no device that has it is reachable".to_owned());
                    }
                    Err(FetchError::Failed(message)) => reason = Some(message),
                }
                break;
            }
        }
        Err(reason.unwrap_or_else(|| "no device has this file".to_owned()))
    }
}

/// The file is the one wanted: its size, then its hash.
async fn verify(path: &Path, wanted: &Wanted) -> Result<(), String> {
    let path = path.to_path_buf();
    let wanted = *wanted;
    tokio::task::spawn_blocking(move || {
        let file = std::fs::File::open(&path).map_err(|error| error.to_string())?;
        let len = file.metadata().map_err(|error| error.to_string())?.len();
        if len != wanted.size {
            return Err(format!("{len} bytes instead of {}", wanted.size));
        }
        let mut hasher = blake3::Hasher::new();
        hasher
            .update_reader(file)
            .map_err(|error| error.to_string())?;
        if *hasher.finalize().as_bytes() != wanted.blob.0 {
            return Err("another file (its hash differs)".to_owned());
        }
        Ok(())
    })
    .await
    .map_err(|error| error.to_string())?
}

async fn file_len(path: &PathBuf) -> Option<u64> {
    tokio::fs::metadata(path)
        .await
        .ok()
        .map(|metadata| metadata.len())
}

async fn remove(path: &Path) {
    let _ = tokio::fs::remove_file(path).await;
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}
