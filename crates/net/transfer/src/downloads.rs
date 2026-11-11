//! The downloads (ADR 0005, section 4): one task that reacts to requests,
//! to ticket answers and to the downloader's events. Nothing waits on a
//! download: a mobile system may finish one after the app was killed, and
//! tell the next start.
//!
//! For each file: ask the members in turn for a ticket; record the file
//! `downloading` and hand it to the downloader; when it ends, check it
//! (size, then BLAKE3) and have the store take it in; on any failure
//! (unreachable, no ticket, a wrong file), the next member. Each member is
//! asked once per file; when none is left, the file failed.
//!
//! At start, the files the storage says are downloading but the downloader
//! no longer runs are settled by their content: there and right, they are
//! kept; otherwise deleted. The file is the truth, not the events.

use std::collections::{HashMap, HashSet};
use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::Arc;

use tape_core::ops::BlobId;
use tape_downloader::{Downloader, Event, Job, Progress};
use tape_network::{Network, PeerId};
use tokio::sync::{mpsc, oneshot, watch};
use tokio::task::JoinHandle;

use crate::tickets::{self, MAX_BLOBS, Ticket};
use crate::{FileKind, InProgress, Sources, Store, Wanted, is_file_of};

/// Failures kept in [`DownloadState::failures`].
pub const MAX_FAILURES: usize = 20;

/// Where the current batch stands. A batch starts when files are requested
/// while nothing is being downloaded, and lasts until none is left:
/// "downloading 12 of 40".
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DownloadState {
    /// Which batch this is: one more for each new batch, so that two
    /// batches with the same counts are told apart.
    pub batch: u64,
    /// Waiting for a ticket.
    pub waiting: usize,
    /// Handed to the downloader.
    pub running: usize,
    pub done: usize,
    pub failed: usize,
    pub bytes_total: u64,
    /// Bytes of the files done, and of the running ones as far as the
    /// downloader reports them (a mobile one may not).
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

/// The URL of a file under a ticket.
pub fn ticket_url(address: SocketAddr, token: &str, blob: BlobId) -> String {
    format!("https://{address}/t/{token}/{blob}")
}

/// Downloads files on request, in the background. Stops when dropped.
pub struct Downloads {
    commands: mpsc::UnboundedSender<Command>,
    state: watch::Receiver<DownloadState>,
    task: JoinHandle<()>,
}

enum Command {
    Request(Vec<Wanted>, oneshot::Sender<usize>),
    Cancel,
}

impl Downloads {
    /// Start, with the platform's downloader and the receiving end of its
    /// events. Must be called within a Tokio runtime.
    pub fn start<N: Network>(
        network: Arc<N>,
        downloader: Arc<dyn Downloader>,
        events: mpsc::UnboundedReceiver<Event>,
        store: Arc<dyn Store>,
        sources: Arc<dyn Sources>,
    ) -> Self {
        let (commands, commands_rx) = mpsc::unbounded_channel();
        let (answers, answers_rx) = mpsc::unbounded_channel();
        let (published, state) = watch::channel(DownloadState::default());
        let progress = downloader.progress();
        let engine = Engine {
            network,
            downloader,
            store,
            sources,
            files: HashMap::new(),
            finished_bytes: 0,
            running_bytes: Progress::new(),
            state: DownloadState::default(),
            published,
            answers,
            asks: 0,
            stopping: HashSet::new(),
        };
        let task = tokio::spawn(engine.run(commands_rx, events, answers_rx, progress));
        Self {
            commands,
            state,
            task,
        }
    }

    /// Download these files, those this device neither has nor downloads
    /// already. Returns how many that is.
    pub async fn request(&self, files: Vec<Wanted>) -> usize {
        let (reply, queued) = oneshot::channel();
        if self.commands.send(Command::Request(files, reply)).is_err() {
            return 0;
        }
        queued.await.unwrap_or(0)
    }

    /// Stop every download of the batch; their files are deleted.
    pub fn cancel(&self) {
        let _ = self.commands.send(Command::Cancel);
    }

    pub fn state(&self) -> watch::Receiver<DownloadState> {
        self.state.clone()
    }
}

impl Drop for Downloads {
    fn drop(&mut self) {
        self.task.abort();
    }
}

struct Engine<N> {
    network: Arc<N>,
    downloader: Arc<dyn Downloader>,
    store: Arc<dyn Store>,
    sources: Arc<dyn Sources>,
    /// The files of the batch not done or failed yet.
    files: HashMap<BlobId, Tracked>,
    finished_bytes: u64,
    running_bytes: Progress,
    state: DownloadState,
    published: watch::Sender<DownloadState>,
    answers: mpsc::UnboundedSender<Answer>,
    /// Ticket requests made so far: each answer names its request.
    asks: u64,
    /// Cancelled downloads that have not ended yet.
    stopping: HashSet<BlobId>,
}

struct Tracked {
    wanted: Wanted,
    /// The members asked already, in vain.
    tried: Vec<PeerId>,
    last_error: Option<String>,
    phase: Phase,
}

enum Phase {
    Waiting,
    /// A ticket asked of a member, by the request numbered so: an answer
    /// to an older request (before a cancel) is not this one's.
    Asking {
        ask: u64,
    },
    /// Handed to the downloader. `peer` is `None` for a download found
    /// running at start (a mobile system's, from before a restart).
    Running {
        peer: Option<PeerId>,
        path: PathBuf,
    },
}

/// A member's answer to a ticket request.
struct Answer {
    ask: u64,
    peer: PeerId,
    blobs: Vec<BlobId>,
    result: Result<Ticket, String>,
}

impl<N: Network> Engine<N> {
    async fn run(
        mut self,
        mut commands: mpsc::UnboundedReceiver<Command>,
        mut events: mpsc::UnboundedReceiver<Event>,
        mut answers: mpsc::UnboundedReceiver<Answer>,
        mut progress: Option<watch::Receiver<Progress>>,
    ) {
        let started = std::time::Instant::now();
        perf_log("startup_settle_start");
        self.settle_leftovers().await;
        perf_log(&format!(
            "startup_settle_end elapsed_ms={}",
            started.elapsed().as_millis()
        ));
        self.publish();
        loop {
            tokio::select! {
                biased;
                Some(event) = events.recv() => self.on_event(event).await,
                Some(answer) = answers.recv() => self.on_answer(answer).await,
                command = commands.recv() => match command {
                    None => return,
                    Some(Command::Request(files, reply)) => {
                        let queued = self.on_request(files).await;
                        let _ = reply.send(queued);
                    }
                    Some(Command::Cancel) => self.on_cancel(),
                },
                Some(bytes) = changed(&mut progress) => self.running_bytes = bytes,
            }
            self.publish();
        }
    }

    /// The rows the storage says are downloading. Those the downloader
    /// still runs (a mobile system's, from before a restart) are followed
    /// like the batch's; the others (the app stopped, or the system
    /// finished them while it was away) are settled by their content.
    async fn settle_leftovers(&mut self) {
        // Unknown is not "nothing running": settling from it could delete
        // live downloads. The rows stay `downloading` and are settled at
        // the next start, or by the event of each when it arrives.
        let Some(active) = self.downloader.active() else {
            eprintln!("[tape-transfer] downloader state unknown; not settling downloads");
            return;
        };
        let active: HashSet<BlobId> = active.into_iter().collect();
        for row in self.store.in_progress().await {
            if active.contains(&row.blob) {
                self.adopt(row);
            } else {
                self.settle(row).await;
            }
        }
    }

    fn adopt(&mut self, row: InProgress) {
        if self.files.is_empty() {
            self.new_batch();
        }
        self.state.bytes_total += row.size;
        self.files.insert(
            row.blob,
            Tracked {
                // Its kind does not matter: it is never asked again.
                wanted: Wanted {
                    blob: row.blob,
                    kind: FileKind::Audio,
                    size: row.size,
                },
                tried: Vec::new(),
                last_error: None,
                phase: Phase::Running {
                    peer: None,
                    path: row.path,
                },
            },
        );
    }

    /// Keep a downloaded file if it is the right one; otherwise delete it.
    async fn settle(&mut self, row: InProgress) {
        let started = std::time::Instant::now();
        let valid = is_file_of(&row.path, row.blob, row.size).await;
        let checked = started.elapsed();
        let finished = valid && self.store.finish(row.blob, &row.path).await.is_ok();
        perf_log(&format!(
            "startup_settle_file size={} hash_ms={} finish_ms={}",
            row.size,
            checked.as_millis(),
            started.elapsed().saturating_sub(checked).as_millis()
        ));
        if finished {
            return;
        }
        self.store.abandon(row.blob).await;
    }

    fn new_batch(&mut self) {
        self.state = DownloadState {
            batch: self.state.batch + 1,
            ..DownloadState::default()
        };
        self.finished_bytes = 0;
    }

    async fn on_request(&mut self, files: Vec<Wanted>) -> usize {
        // A file whose cancelled download has not ended still has its row:
        // it is asked again once that download ends, whatever the row says
        // now.
        let (again, others): (Vec<Wanted>, Vec<Wanted>) = files
            .into_iter()
            .partition(|wanted| self.stopping.contains(&wanted.blob));
        let mut absent = self.store.absent(others).await;
        absent.extend(again);
        let mut queued = 0;
        for wanted in absent {
            if self.files.contains_key(&wanted.blob) {
                continue;
            }
            if self.files.is_empty() {
                self.new_batch();
            }
            self.state.bytes_total += wanted.size;
            self.files.insert(
                wanted.blob,
                Tracked {
                    wanted,
                    tried: Vec::new(),
                    last_error: None,
                    phase: Phase::Waiting,
                },
            );
            queued += 1;
        }
        self.dispatch().await;
        queued
    }

    /// Ask a ticket for every waiting file, from the next member it was not
    /// asked of; a file with no member left failed. A file whose cancelled
    /// download has not ended yet waits for it.
    async fn dispatch(&mut self) {
        let peers = self.sources.peers();
        let mut asks: Vec<(PeerId, u64, Vec<BlobId>)> = Vec::new();
        let mut exhausted = Vec::new();
        for (blob, tracked) in &mut self.files {
            if !matches!(tracked.phase, Phase::Waiting) || self.stopping.contains(blob) {
                continue;
            }
            let Some(peer) = peers.iter().find(|peer| !tracked.tried.contains(peer)) else {
                exhausted.push(*blob);
                continue;
            };
            let ask = match asks.iter_mut().find(|(asked, _, _)| asked == peer) {
                Some((_, ask, blobs)) => {
                    blobs.push(*blob);
                    *ask
                }
                None => {
                    self.asks += 1;
                    asks.push((peer.clone(), self.asks, vec![*blob]));
                    self.asks
                }
            };
            tracked.phase = Phase::Asking { ask };
        }
        for blob in exhausted {
            let reason = match self
                .files
                .get(&blob)
                .and_then(|tracked| tracked.last_error.clone())
            {
                Some(error) => error,
                None if peers.is_empty() => "no device to download from".to_owned(),
                None => "no device has it".to_owned(),
            };
            self.fail(blob, reason);
        }
        let library = self.sources.library();
        for (peer, ask, blobs) in asks {
            for chunk in blobs.chunks(MAX_BLOBS) {
                let network = Arc::clone(&self.network);
                let answers = self.answers.clone();
                let library = library.clone();
                let peer = peer.clone();
                let blobs = chunk.to_vec();
                tokio::spawn(async move {
                    let result = tickets::ask(&*network, &peer, &library, &blobs).await;
                    let _ = answers.send(Answer {
                        ask,
                        peer,
                        blobs,
                        result,
                    });
                });
            }
        }
    }

    async fn on_answer(&mut self, answer: Answer) {
        let Answer {
            ask,
            peer,
            blobs,
            result,
        } = answer;
        // Only the files still waiting for this very request: the batch may
        // have been cancelled, and the files asked again, meanwhile.
        let asked: Vec<BlobId> = blobs
            .into_iter()
            .filter(|blob| {
                self.files.get(blob).is_some_and(
                    |tracked| matches!(&tracked.phase, Phase::Asking { ask: at, .. } if *at == ask),
                )
            })
            .collect();
        let ticket = match result {
            Ok(ticket) => ticket,
            Err(error) => {
                // Not for a batch cancelled meanwhile: nothing was waiting.
                if !asked.is_empty() {
                    self.sources.member_failed(&peer);
                }
                for blob in asked {
                    self.try_elsewhere(blob, Some(&peer), error.clone());
                }
                self.dispatch().await;
                return;
            }
        };
        let offered: HashMap<BlobId, Option<String>> = ticket.files.into_iter().collect();
        let address = self.sources.address(&peer);
        let mut jobs = Vec::new();
        for blob in asked {
            let Some(extension) = offered.get(&blob) else {
                self.try_elsewhere(blob, Some(&peer), format!("{peer} does not have it"));
                continue;
            };
            let Some(address) = address else {
                self.try_elsewhere(blob, Some(&peer), format!("no address for {peer}"));
                continue;
            };
            let wanted = self.files[&blob].wanted;
            let path = self.store.destination(&wanted, extension.as_deref());
            match self.store.begin(&wanted, &path).await {
                Ok(true) => {}
                // The device got it meanwhile (imported, or downloaded for
                // another request).
                Ok(false) => {
                    self.done(blob);
                    continue;
                }
                Err(error) => {
                    self.fail(blob, error);
                    continue;
                }
            }
            jobs.push(Job {
                id: blob,
                url: ticket_url(address, &ticket.token, blob),
                destination: path.clone(),
                size: wanted.size,
            });
            if let Some(tracked) = self.files.get_mut(&blob) {
                tracked.phase = Phase::Running {
                    peer: Some(peer.clone()),
                    path,
                };
            }
        }
        if !jobs.is_empty() {
            let started = std::time::Instant::now();
            let count = jobs.len();
            self.downloader.submit(jobs);
            perf_log(&format!(
                "submit count={count} elapsed_ms={}",
                started.elapsed().as_millis()
            ));
        }
        self.dispatch().await;
    }

    async fn on_event(&mut self, event: Event) {
        let blob = match &event {
            Event::Finished(blob) | Event::Failed { id: blob, .. } => *blob,
        };
        // The end of a cancelled download: its file and row go, and the
        // file may be asked again.
        if self.stopping.remove(&blob) {
            self.store.abandon(blob).await;
            self.dispatch().await;
            return;
        }
        let running = self
            .files
            .get(&blob)
            .and_then(|tracked| match &tracked.phase {
                Phase::Running { peer, path } => {
                    Some((peer.clone(), path.clone(), tracked.wanted.size))
                }
                _ => None,
            });
        let Some((peer, path, size)) = running else {
            // Not one of ours (it ended while the app was away): its file
            // says how it ended.
            if !self.files.contains_key(&blob)
                && let Some(row) = self
                    .store
                    .in_progress()
                    .await
                    .into_iter()
                    .find(|row| row.blob == blob)
            {
                self.settle(row).await;
            }
            return;
        };
        match event {
            Event::Finished(_) => {
                let started = std::time::Instant::now();
                let valid = is_file_of(&path, blob, size).await;
                let checked = started.elapsed();
                if !valid {
                    self.store.abandon(blob).await;
                    let from = peer
                        .as_ref()
                        .map_or("the device".to_owned(), |p| p.to_string());
                    self.try_elsewhere(blob, peer.as_ref(), format!("{from} sent a wrong file"));
                } else {
                    let result = self.store.finish(blob, &path).await;
                    perf_log(&format!(
                        "settled blob={blob} size={size} hash_ms={} finish_ms={}",
                        checked.as_millis(),
                        started.elapsed().saturating_sub(checked).as_millis()
                    ));
                    match result {
                        Ok(()) => self.done(blob),
                        Err(error) => {
                            self.store.abandon(blob).await;
                            self.fail(blob, error);
                        }
                    }
                }
            }
            Event::Failed { reason, .. } => {
                self.store.abandon(blob).await;
                if let Some(peer) = &peer {
                    self.sources.member_failed(peer);
                }
                self.try_elsewhere(blob, peer.as_ref(), reason);
            }
        }
        self.dispatch().await;
    }

    /// Stop the batch. Running downloads are cancelled; their files and
    /// rows go when each ends (the downloader may still be writing).
    fn on_cancel(&mut self) {
        let running: Vec<BlobId> = self
            .files
            .iter()
            .filter(|(_, tracked)| matches!(tracked.phase, Phase::Running { .. }))
            .map(|(blob, _)| *blob)
            .collect();
        self.files.clear();
        self.stopping.extend(running.iter().copied());
        self.downloader.cancel(&running);
    }

    /// Ask the next member. A download found running at start has no
    /// member to fall back on: it failed.
    fn try_elsewhere(&mut self, blob: BlobId, peer: Option<&PeerId>, reason: String) {
        let Some(peer) = peer else {
            self.fail(blob, reason);
            return;
        };
        if let Some(tracked) = self.files.get_mut(&blob) {
            tracked.tried.push(peer.clone());
            tracked.last_error = Some(reason);
            tracked.phase = Phase::Waiting;
        }
    }

    fn done(&mut self, blob: BlobId) {
        if let Some(tracked) = self.files.remove(&blob) {
            self.state.done += 1;
            self.finished_bytes += tracked.wanted.size;
        }
    }

    fn fail(&mut self, blob: BlobId, reason: String) {
        if self.files.remove(&blob).is_none() {
            return;
        }
        self.state.failed += 1;
        self.state.failures.push(Failure { blob, reason });
        let excess = self.state.failures.len().saturating_sub(MAX_FAILURES);
        self.state.failures.drain(..excess);
    }

    fn publish(&mut self) {
        let mut waiting = 0;
        let mut running = 0;
        let mut running_bytes = 0;
        for (blob, tracked) in &self.files {
            match tracked.phase {
                Phase::Waiting | Phase::Asking { .. } => waiting += 1,
                Phase::Running { .. } => {
                    running += 1;
                    running_bytes += self.running_bytes.get(blob).copied().unwrap_or(0);
                }
            }
        }
        self.state.waiting = waiting;
        self.state.running = running;
        self.state.bytes_done = self.finished_bytes + running_bytes;
        let state = self.state.clone();
        self.published.send_if_modified(|published| {
            let changed = *published != state;
            *published = state;
            changed
        });
    }
}

/// The downloader's next progress report; never, if it does not report.
async fn changed(progress: &mut Option<watch::Receiver<Progress>>) -> Option<Progress> {
    match progress {
        Some(receiver) => match receiver.changed().await {
            Ok(()) => Some(receiver.borrow_and_update().clone()),
            Err(_) => {
                *progress = None;
                std::future::pending().await
            }
        },
        None => std::future::pending().await,
    }
}

/// Transfer timings go to logcat on Android; stderr is discarded by app processes.
fn perf_log(message: &str) {
    #[cfg(target_os = "android")]
    {
        #[link(name = "log")]
        unsafe extern "C" {
            fn __android_log_write(
                priority: i32,
                tag: *const std::ffi::c_char,
                text: *const std::ffi::c_char,
            ) -> i32;
        }
        if let Ok(text) = std::ffi::CString::new(message) {
            // SAFETY: both pointers are valid NUL-terminated strings for this synchronous call.
            unsafe {
                __android_log_write(4, c"TapeTransferPerf".as_ptr(), text.as_ptr());
            }
        }
    }
    #[cfg(not(target_os = "android"))]
    eprintln!("[tape-download-perf] {message}");
}
