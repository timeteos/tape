//! The downloads (ADR 0005, section 4): one task that reacts to requests,
//! to ticket answers and to the downloader's events. Nothing waits on a
//! download: a mobile system may finish one after the app was killed, and
//! tell the next start.
//!
//! For each file: ask the members of the sources it was requested with in
//! turn for a ticket, for their library; record the file
//! `downloading` and hand it to the downloader; when it ends, check it
//! (size, then BLAKE3) and have the store take it in. What a failure leads
//! to depends on whose side failed ([`Failure`]): the peer's makes the next
//! member be asked (each once per file; when none is left, the file
//! failed); this device's fails the file; a full disk pauses everything; a
//! cancellation drops it silently.
//!
//! At start, the files the storage says are downloading but the downloader
//! no longer runs are settled by their content: there and right, they are
//! kept; otherwise deleted. The file is the truth, not the events.
//!
//! The published [`DownloadState`] is small whatever the queue's size: its
//! counters are kept up to date as files change phase, never counted again.

use std::collections::{HashMap, HashSet};
use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::Arc;

use tape_core::ops::BlobId;
use tape_downloader::{Downloader, Event, Failure, Job, Progress};
use tape_network::{Network, PeerId};
use tokio::sync::{Semaphore, mpsc, oneshot, watch};
use tokio::task::{JoinHandle, JoinSet};

use crate::tickets::{self, MAX_BLOBS, Ticket};
use crate::{FileKind, InProgress, Sources, Store, Wanted};

/// Failures kept in [`DownloadState::failures`].
pub const MAX_FAILURES: usize = 20;

/// Files kept in [`DownloadState::finished`].
pub const MAX_FINISHED: usize = 32;

/// Where the downloads stand. Small whatever the queue's size: no per-file
/// map of the queue.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DownloadState {
    /// Bumped whenever a file's row changes in the store (begin, finish,
    /// abandon) or the failures change: what the app shows of each file may
    /// have changed, and its views are to be read again.
    pub generation: u64,
    /// Bumped each time a new batch starts from an empty queue, so observers
    /// can tell batches apart even if the idle state between them is skipped.
    pub batch_id: u64,
    /// Files queued, waiting for a ticket or running, and their bytes.
    pub remaining: usize,
    pub remaining_bytes: u64,
    /// Files downloaded since the queue was last empty, and their bytes.
    pub done: usize,
    pub done_bytes: u64,
    /// Monotonic bytes received since the queue was last empty (progress
    /// deltas plus completed remainders; unaffected by cancellations/failures).
    pub transferred_bytes: u64,
    /// The running files: bytes received (as far as the downloader reports
    /// them), of their size. A handful of entries.
    pub running: HashMap<BlobId, (u64, u64)>,
    /// The audio files downloaded last, the latest last, at most
    /// [`MAX_FINISHED`]: no longer running, while their rows may not say yet
    /// that they are here. A file asked for again leaves them.
    pub finished: Vec<BlobId>,
    /// This session's failures, the latest last, at most [`MAX_FAILURES`].
    /// A file asked for again leaves them.
    pub failures: Vec<FailedFile>,
    /// Why nothing is handed to the downloader any more (a full disk). The
    /// queue stays; the next request resumes it.
    pub paused: Option<String>,
    /// Cancelled jobs whose downloader has yet to finish.
    pub cancelling: bool,
    /// Covers (silent files) queued, waiting for a ticket or running.
    pub covers_remaining: usize,
    /// Covers downloaded since none remained.
    pub covers_done: usize,
}

impl DownloadState {
    /// No visible (audio) files queued.
    pub fn is_idle(&self) -> bool {
        self.remaining == 0
    }

    /// Nothing queued at all (neither visible audio nor silent artwork).
    pub fn is_queue_empty(&self) -> bool {
        self.remaining == 0 && self.covers_remaining == 0
    }

    pub fn can_start_background(&self) -> bool {
        self.is_queue_empty() && self.paused.is_none() && !self.cancelling
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FailedFile {
    pub blob: BlobId,
    pub kind: FileKind,
    pub reason: String,
}

/// Why the downloads pause on a full disk.
pub const NO_SPACE: &str = "This device is out of space: downloads are paused. \
                            Free some space, then download again.";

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
    Request {
        files: Vec<Wanted>,
        sources: Arc<dyn Sources>,
        only_if_idle: bool,
        reply: oneshot::Sender<Option<usize>>,
    },
    /// `None`: everything.
    Cancel(Option<Vec<BlobId>>, oneshot::Sender<()>),
    ClearFailures,
}

impl Downloads {
    /// Start, with the platform's downloader and the receiving end of its
    /// events. Must be called within a Tokio runtime.
    pub fn start<N: Network>(
        network: Arc<N>,
        downloader: Arc<dyn Downloader>,
        events: mpsc::UnboundedReceiver<Event>,
        store: Arc<dyn Store>,
    ) -> Self {
        let (commands, commands_rx) = mpsc::unbounded_channel();
        let (answers, answers_rx) = mpsc::unbounded_channel();
        let (published, state) = watch::channel(DownloadState::default());
        let progress = downloader.progress();
        let reports_progress = progress.is_some();
        let engine = Engine {
            network,
            downloader,
            store,
            files: HashMap::new(),
            waiting: Vec::new(),
            state: DownloadState::default(),
            published,
            answers,
            asks: 0,
            stopping: HashMap::new(),
            verifying: HashSet::new(),
            workers: JoinSet::new(),
            turns: Arc::new(Semaphore::new(
                std::thread::available_parallelism().map_or(1, |count| count.get().min(8)),
            )),
            reports_progress,
        };
        let task = tokio::spawn(engine.run(commands_rx, events, answers_rx, progress));
        Self {
            commands,
            state,
            task,
        }
    }

    /// Download these files, those this device neither has nor downloads
    /// already, from `sources`' members, for its library. Returns how many
    /// that is, once they are queued (and the state shows them). Resumes
    /// paused downloads if it queues a file.
    pub async fn request(&self, files: Vec<Wanted>, sources: Arc<dyn Sources>) -> usize {
        self.send_request(files, sources, false).await.unwrap_or(0)
    }

    /// Admit a background batch only when the queue and downloader are idle.
    /// Returns whether the engine accepted the request, even if every file was present.
    pub async fn request_if_idle(&self, files: Vec<Wanted>, sources: Arc<dyn Sources>) -> bool {
        self.send_request(files, sources, true).await.is_some()
    }

    async fn send_request(
        &self,
        files: Vec<Wanted>,
        sources: Arc<dyn Sources>,
        only_if_idle: bool,
    ) -> Option<usize> {
        let (reply, queued) = oneshot::channel();
        self.commands
            .send(Command::Request {
                files,
                sources,
                only_if_idle,
                reply,
            })
            .ok()?;
        queued.await.ok().flatten()
    }

    /// Stop downloading these files; those running are cancelled and their
    /// files deleted. Returns once they have left the queue: none of them
    /// becomes present after that.
    pub async fn cancel(&self, blobs: Vec<BlobId>) {
        self.send_cancel(Some(blobs)).await;
    }

    /// Stop every download. A pause ends when the queue is empty.
    pub async fn cancel_all(&self) {
        self.send_cancel(None).await;
    }

    async fn send_cancel(&self, blobs: Option<Vec<BlobId>>) {
        let (reply, done) = oneshot::channel();
        if self.commands.send(Command::Cancel(blobs, reply)).is_ok() {
            let _ = done.await;
        }
    }

    /// Forget this session's failures (the user saw them).
    pub fn clear_failures(&self) {
        let _ = self.commands.send(Command::ClearFailures);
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
    /// The queue: the files not done, failed or cancelled yet.
    files: HashMap<BlobId, Tracked>,
    /// The files of the queue that wait for a ticket (and maybe others that
    /// left it meanwhile): [`Engine::dispatch`] walks these alone.
    waiting: Vec<BlobId>,
    /// Published after each event; its counters follow the queue.
    state: DownloadState,
    published: watch::Sender<DownloadState>,
    answers: mpsc::UnboundedSender<Answer>,
    /// Ticket requests made so far: each answer names its request.
    asks: u64,
    /// Cancelled downloads that have not ended yet.
    stopping: HashMap<BlobId, FileKind>,
    verifying: HashSet<BlobId>,
    workers: JoinSet<(InProgress, bool)>,
    turns: Arc<Semaphore>,
    /// Whether the platform downloader reports byte progress.
    reports_progress: bool,
}

struct Tracked {
    wanted: Wanted,
    /// Whom to ask, for which library: the request's. `None` for a
    /// download found running at start, which is never asked again.
    sources: Option<Arc<dyn Sources>>,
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
        started: bool,
    },
}

/// A ticket request: files of one library, asked of one member.
struct Ask {
    number: u64,
    sources: Arc<dyn Sources>,
    library: String,
    peer: PeerId,
    blobs: Vec<BlobId>,
}

/// A member's answer to a ticket request.
struct Answer {
    ask: u64,
    peer: PeerId,
    sources: Arc<dyn Sources>,
    blobs: Vec<BlobId>,
    result: Result<Ticket, String>,
}

/// Covers download silently: only audio files show in the byte counts, the
/// running files, the failure list and platform download notifications.
/// Covers are only counted ([`DownloadState::covers_remaining`]).
fn is_visible(kind: FileKind) -> bool {
    kind == FileKind::Audio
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
        let mut verified = Vec::new();
        let mut flush_at = None;
        loop {
            tokio::select! {
                Some(result) = self.workers.join_next(), if !self.workers.is_empty() => {
                    let result = result.expect("verification worker returns its file");
                    verified.push(result);
                    flush_at.get_or_insert_with(|| tokio::time::Instant::now()
                        + std::time::Duration::from_millis(10));
                }
                () = wait_for_batch(flush_at) => {
                    self.on_verified(std::mem::take(&mut verified)).await;
                    flush_at = None;
                }
                Some(event) = events.recv() => self.on_event(event).await,
                Some(answer) = answers.recv() => self.on_answer(answer).await,
                command = commands.recv() => match command {
                    None => return,
                    Some(Command::Request { files, sources, only_if_idle, reply }) => {
                        if only_if_idle && !self.state.can_start_background() {
                            let _ = reply.send(None);
                            continue;
                        }
                        let queued = self.on_request(files, sources).await;
                        self.publish();
                        let _ = reply.send(Some(queued));
                    }
                    Some(Command::Cancel(blobs, reply)) => {
                        self.on_cancel(blobs);
                        self.publish();
                        let _ = reply.send(());
                    }
                    Some(Command::ClearFailures) => {
                        if !self.state.failures.is_empty() {
                            self.state.failures.clear();
                            self.state.generation += 1;
                        }
                    }
                },
                Some(bytes) = changed(&mut progress) => self.on_progress(&bytes),
            }
            self.publish();
        }
    }

    /// The rows the storage says are downloading. Those the downloader
    /// still runs (a mobile system's, from before a restart) are followed
    /// like the others; the others (the app stopped, or the system
    /// finished them while it was away) are settled by their content.
    async fn settle_leftovers(&mut self) {
        // Unknown is not "nothing running": settling from it could delete
        // live downloads. The rows stay `downloading` and are settled at
        // the next start, or by the event of each when it arrives.
        let Some(active) = self.downloader.active() else {
            log::warn!("downloader state unknown; not settling downloads");
            return;
        };
        let active: HashSet<BlobId> = active.into_iter().collect();
        for row in self.store.in_progress().await {
            if active.contains(&row.blob) {
                let wanted = Wanted {
                    blob: row.blob,
                    kind: row.kind,
                    size: row.size,
                };
                self.queue(wanted, None);
                self.set_running(row.blob, None, row.path, true);
            } else {
                self.verify(row);
            }
        }
        // Settle inactive leftovers (verified in parallel across `self.turns`)
        // before admitting commands so a request for an invalid leftover is not
        // skipped by `Store::absent` while its stale `Downloading` row still sits
        // in storage.
        let mut verified = Vec::new();
        while let Some(result) = self.workers.join_next().await {
            let result = result.expect("verification worker returns its file");
            verified.push(result);
        }
        if !verified.is_empty() {
            self.on_verified(verified).await;
        }
    }

    fn verify(&mut self, row: InProgress) {
        if self.verifying.insert(row.blob) {
            let store = Arc::clone(&self.store);
            let turns = Arc::clone(&self.turns);
            self.workers.spawn(async move {
                let _turn = turns
                    .acquire()
                    .await
                    .expect("verification semaphore stays open");
                let valid = store.verify(&row).await;
                (row, valid)
            });
        }
    }

    async fn abandon_stopped(&mut self, blob: BlobId, kind: FileKind) {
        self.abandon(blob, kind).await;
        // Re-requested while stopping or paused back to waiting.
        if self
            .files
            .get(&blob)
            .is_some_and(|tracked| is_visible(tracked.wanted.kind))
        {
            self.store.queued(&[blob]);
        }
    }

    async fn on_verified(&mut self, results: Vec<(InProgress, bool)>) {
        let mut finished = Vec::new();
        for (row, valid) in results {
            self.verifying.remove(&row.blob);
            if let Some(kind) = self.stopping.remove(&row.blob) {
                self.abandon_stopped(row.blob, kind).await;
            } else if valid {
                finished.push(row);
            } else if !self.files.contains_key(&row.blob) {
                // Left by an earlier session and not followed: it goes quietly.
                self.abandon(row.blob, row.kind).await;
            } else {
                let peer = self
                    .files
                    .get(&row.blob)
                    .and_then(|tracked| match &tracked.phase {
                        Phase::Running { peer, .. } => peer.clone(),
                        _ => None,
                    });
                self.abandon(row.blob, row.kind).await;
                let from = peer
                    .as_ref()
                    .map_or_else(|| "the device".to_owned(), ToString::to_string);
                self.try_elsewhere(row.blob, peer.as_ref(), format!("{from} sent a wrong file"));
            }
        }
        if !finished.is_empty() {
            let result = self.store.finish_many(&finished).await;
            self.state.generation += 1;
            for row in finished {
                match &result {
                    Ok(()) => self.done(row.blob),
                    Err(error) => {
                        self.abandon(row.blob, row.kind).await;
                        self.fail(row.blob, error.clone());
                    }
                }
            }
        }
        self.dispatch().await;
    }

    async fn on_request(&mut self, files: Vec<Wanted>, sources: Arc<dyn Sources>) -> usize {
        // A file whose cancelled download has not ended still has its row:
        // it is asked again once that download ends, whatever the row says
        // now.
        let (again, others): (Vec<Wanted>, Vec<Wanted>) = files
            .into_iter()
            .partition(|wanted| self.stopping.contains_key(&wanted.blob));
        let mut absent = self.store.absent(others).await;
        absent.extend(again);
        let mut visible_queued = Vec::new();
        for wanted in absent {
            if self.files.contains_key(&wanted.blob) {
                continue;
            }
            if is_visible(wanted.kind) {
                visible_queued.push(wanted.blob);
            }
            self.queue(wanted, Some(Arc::clone(&sources)));
        }
        // A visible file queued: resumed, and shown pending before any ticket round-trip.
        if !visible_queued.is_empty() {
            self.state.paused = None;
            self.state.generation += 1;
            self.store.queued(&visible_queued);
        }
        self.dispatch().await;
        visible_queued.len()
    }

    /// Ask a ticket for every waiting file, from the next member of its
    /// sources it was not asked of, for its library; a file with no member
    /// left failed. A file whose cancelled download has not ended yet waits
    /// for it; nothing is asked while paused.
    async fn dispatch(&mut self) {
        if self.state.paused.is_some() || self.waiting.is_empty() {
            return;
        }
        // Each library's members, read once.
        let mut members: Vec<(String, Vec<PeerId>)> = Vec::new();
        let mut asks: Vec<Ask> = Vec::new();
        // With whether there was no member at all.
        let mut exhausted = Vec::new();
        let mut still = Vec::new();
        for blob in std::mem::take(&mut self.waiting) {
            let Some(tracked) = self.files.get_mut(&blob) else {
                continue;
            };
            if !matches!(tracked.phase, Phase::Waiting) {
                continue;
            }
            if self.stopping.contains_key(&blob) {
                still.push(blob);
                continue;
            }
            let Some(sources) = &tracked.sources else {
                exhausted.push((blob, true));
                continue;
            };
            let library = sources.library();
            let peers = match members.iter().position(|(known, _)| *known == library) {
                Some(at) => &members[at].1,
                None => {
                    members.push((library.clone(), sources.peers()));
                    &members[members.len() - 1].1
                }
            };
            let Some(peer) = peers.iter().find(|peer| !tracked.tried.contains(peer)) else {
                exhausted.push((blob, peers.is_empty()));
                continue;
            };
            let asked = (asks.iter_mut()).find(|ask| ask.library == library && ask.peer == *peer);
            let ask = match asked {
                Some(ask) => {
                    ask.blobs.push(blob);
                    ask.number
                }
                None => {
                    self.asks += 1;
                    asks.push(Ask {
                        number: self.asks,
                        sources: Arc::clone(sources),
                        library,
                        peer: peer.clone(),
                        blobs: vec![blob],
                    });
                    self.asks
                }
            };
            tracked.phase = Phase::Asking { ask };
        }
        self.waiting = still;
        for (blob, nobody) in exhausted {
            let reason = match self
                .files
                .get(&blob)
                .and_then(|tracked| tracked.last_error.clone())
            {
                Some(error) => error,
                None if nobody => "no device to download from".to_owned(),
                None => "no device has it".to_owned(),
            };
            self.fail(blob, reason);
        }
        for ask in asks {
            for chunk in ask.blobs.chunks(MAX_BLOBS) {
                let network = Arc::clone(&self.network);
                let answers = self.answers.clone();
                let sources = Arc::clone(&ask.sources);
                let library = ask.library.clone();
                let peer = ask.peer.clone();
                let blobs = chunk.to_vec();
                let number = ask.number;
                tokio::spawn(async move {
                    let result = tickets::ask(&*network, &peer, &library, &blobs).await;
                    let _ = answers.send(Answer {
                        ask: number,
                        peer,
                        sources,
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
            sources,
            blobs,
            result,
        } = answer;
        // Only the files still waiting for this very request: they may have
        // been cancelled, and asked again, meanwhile.
        let asked: Vec<BlobId> = blobs
            .into_iter()
            .filter(|blob| {
                self.files.get(blob).is_some_and(
                    |tracked| matches!(&tracked.phase, Phase::Asking { ask: at } if *at == ask),
                )
            })
            .collect();
        // Paused meanwhile: nothing is handed over; they wait for the next
        // request, the member not counted as tried.
        if self.state.paused.is_some() {
            for blob in asked {
                self.set_waiting(blob);
            }
            return;
        }
        let ticket = match result {
            Ok(ticket) => ticket,
            Err(error) => {
                // Not for files cancelled meanwhile: nothing was waiting.
                if !asked.is_empty() {
                    sources.member_failed(&peer);
                }
                for blob in asked {
                    self.try_elsewhere(blob, Some(&peer), error.clone());
                }
                self.dispatch().await;
                return;
            }
        };
        let offered: HashMap<BlobId, Option<String>> = ticket.files.into_iter().collect();
        let address = sources.address(&peer);
        let mut destinations = Vec::new();
        for blob in asked {
            let Some(extension) = offered.get(&blob) else {
                self.try_elsewhere(blob, Some(&peer), format!("{peer} does not have it"));
                continue;
            };
            if address.is_none() {
                self.try_elsewhere(blob, Some(&peer), format!("no address for {peer}"));
                continue;
            }
            let wanted = self.files[&blob].wanted;
            let path = self.store.destination(&wanted, extension.as_deref());
            destinations.push((wanted, path));
        }
        let mut jobs = Vec::new();
        if let Some(address) = address.filter(|_| !destinations.is_empty()) {
            match self.store.begin_many(&destinations).await {
                Err(error) => {
                    for (wanted, _) in destinations {
                        self.fail(wanted.blob, error.clone());
                    }
                }
                Ok(claimed) => {
                    for ((wanted, path), claimed) in destinations.into_iter().zip(claimed) {
                        let blob = wanted.blob;
                        if !claimed {
                            if is_visible(wanted.kind) {
                                self.store.dequeued(&[blob]);
                            }
                            self.done(blob);
                            continue;
                        }
                        let visible = is_visible(wanted.kind);
                        jobs.push(Job {
                            id: blob,
                            url: ticket_url(address, &ticket.token, blob),
                            destination: path.clone(),
                            size: wanted.size,
                            silent: !visible,
                        });
                        let started = !self.reports_progress || !visible;
                        self.set_running(blob, Some(peer.clone()), path, started);
                        if visible {
                            self.state.generation += 1;
                            if started {
                                self.store.started(blob);
                            }
                        }
                    }
                }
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
        if self.verifying.contains(&blob) {
            return;
        }
        if let Some(kind) = self.stopping.remove(&blob) {
            self.abandon_stopped(blob, kind).await;
            self.dispatch().await;
            return;
        }
        let running = self
            .files
            .get(&blob)
            .and_then(|tracked| match &tracked.phase {
                Phase::Running { peer, path, .. } => Some((
                    peer.clone(),
                    path.clone(),
                    tracked.wanted.kind,
                    tracked.wanted.size,
                    tracked.sources.clone(),
                )),
                _ => None,
            });
        let Some((peer, path, kind, size, sources)) = running else {
            // Not one of ours (it ended while the app was away): its file
            // says how it ended.
            if !self.files.contains_key(&blob)
                && let Some(row) = self.store.downloading(blob).await
            {
                self.verify(row);
            }
            return;
        };
        match event {
            Event::Finished(_) => {
                // Every byte is here, whatever the last report said: the
                // file shows complete while it is checked.
                self.on_progress(&Progress::from([(blob, size)]));
                self.verify(InProgress {
                    blob,
                    kind,
                    path,
                    size,
                });
            }
            Event::Failed { failure, .. } => {
                self.abandon(blob, kind).await;
                match failure {
                    // Stopped by someone else (the system): nothing to say.
                    Failure::Cancelled => {
                        self.take(blob);
                    }
                    Failure::Peer(reason) => {
                        if let (Some(peer), Some(sources)) = (&peer, &sources) {
                            sources.member_failed(peer);
                        }
                        self.try_elsewhere(blob, peer.as_ref(), reason);
                    }
                    Failure::Local(reason) => self.fail(blob, reason),
                    Failure::NoSpace => {
                        if is_visible(kind) {
                            self.pause(blob);
                        } else {
                            self.fail(blob, NO_SPACE.to_owned());
                        }
                    }
                }
            }
        }
        self.dispatch().await;
    }

    fn on_progress(&mut self, bytes: &Progress) {
        for (blob, received) in bytes {
            if let Some((shown, size)) = self.state.running.get_mut(blob) {
                let next = (*received).min(*size);
                self.state.transferred_bytes += next.saturating_sub(*shown);
                *shown = next;
                if next > 0
                    && let Some(Tracked {
                        phase: Phase::Running { started, .. },
                        ..
                    }) = self.files.get_mut(blob)
                    && !*started
                {
                    *started = true;
                    self.state.generation += 1;
                    self.store.started(*blob);
                }
            }
        }
    }

    /// Stop these files (`None`: all of them). Running downloads are
    /// cancelled; their files and rows go when each ends (the downloader
    /// may still be writing).
    fn on_cancel(&mut self, blobs: Option<Vec<BlobId>>) {
        let blobs = blobs.unwrap_or_else(|| self.files.keys().copied().collect());
        let mut running = Vec::new();
        let mut dequeued = Vec::new();
        for blob in blobs {
            match self.take(blob) {
                Some(Tracked {
                    phase: Phase::Running { .. },
                    wanted,
                    ..
                }) => {
                    self.stopping.insert(blob, wanted.kind);
                    if !self.verifying.contains(&blob) {
                        running.push(blob);
                    }
                }
                Some(tracked) => {
                    if is_visible(tracked.wanted.kind) {
                        dequeued.push(blob);
                    }
                }
                None => {}
            }
        }
        if !dequeued.is_empty() {
            self.store.dequeued(&dequeued);
            self.state.generation += 1;
        }
        // Nothing visible left to pause.
        if self.state.remaining == 0 {
            self.state.paused = None;
        }
        if !running.is_empty() {
            // Shown before the downloader is told: a mobile system may take
            // seconds to stop many downloads.
            self.publish();
            self.downloader.cancel(&running);
        }
    }

    /// The disk is full: hand nothing more over, and stop what runs; the
    /// files stay queued, without counting as tried, until the next
    /// request. `blob` is the file that found the disk full.
    fn pause(&mut self, blob: BlobId) {
        self.state.paused = Some(NO_SPACE.to_owned());
        let running: Vec<(BlobId, bool, FileKind)> = (self.files.iter())
            .filter_map(|(running, tracked)| match &tracked.phase {
                Phase::Running { peer, .. } => {
                    Some((*running, peer.is_none(), tracked.wanted.kind))
                }
                _ => None,
            })
            .collect();
        let mut others = Vec::new();
        for (running, adopted, kind) in running {
            // `blob` has ended; the others end when the downloader says so,
            // and their rows go then.
            if running != blob {
                self.stopping.insert(running, kind);
                others.push(running);
            }
            if adopted {
                // Found running at start: its kind is unknown, it cannot be
                // asked again.
                self.take(running);
            } else {
                self.set_waiting(running);
                // `blob`'s row was already abandoned before `pause`; restore its
                // pending marker right away (the others restore theirs on cancel end).
                if running == blob && is_visible(kind) {
                    self.state.generation += 1;
                    self.store.queued(&[running]);
                }
            }
        }
        others.retain(|blob| !self.verifying.contains(blob));
        if !others.is_empty() {
            self.downloader.cancel(&others);
        }
    }

    /// Ask the next member. A download found running at start has no
    /// member to fall back on: it failed.
    fn try_elsewhere(&mut self, blob: BlobId, peer: Option<&PeerId>, reason: String) {
        let Some(peer) = peer else {
            self.fail(blob, reason);
            return;
        };
        let visible_running = self.files.get(&blob).is_some_and(|tracked| {
            is_visible(tracked.wanted.kind) && matches!(tracked.phase, Phase::Running { .. })
        });
        if let Some(tracked) = self.files.get_mut(&blob) {
            tracked.tried.push(peer.clone());
            tracked.last_error = Some(reason);
        }
        self.set_waiting(blob);
        if visible_running {
            self.store.queued(&[blob]);
        }
    }

    // ---- The queue and its counters --------------------------------------

    fn queue(&mut self, wanted: Wanted, sources: Option<Arc<dyn Sources>>) {
        if is_visible(wanted.kind) {
            if self.state.remaining == 0 {
                self.state.batch_id += 1;
                self.state.done = 0;
                self.state.done_bytes = 0;
                self.state.transferred_bytes = 0;
            }
            let before = self.state.failures.len();
            self.state
                .failures
                .retain(|failure| failure.blob != wanted.blob);
            if self.state.failures.len() != before {
                self.state.generation += 1;
            }
            self.state.finished.retain(|blob| *blob != wanted.blob);
            self.state.remaining += 1;
            self.state.remaining_bytes += wanted.size;
        } else {
            if self.state.covers_remaining == 0 {
                self.state.covers_done = 0;
            }
            self.state.covers_remaining += 1;
        }
        self.files.insert(
            wanted.blob,
            Tracked {
                wanted,
                sources,
                tried: Vec::new(),
                last_error: None,
                phase: Phase::Waiting,
            },
        );
        self.waiting.push(wanted.blob);
    }

    fn set_waiting(&mut self, blob: BlobId) {
        if let Some(tracked) = self.files.get_mut(&blob) {
            tracked.phase = Phase::Waiting;
            self.state.running.remove(&blob);
            self.waiting.push(blob);
        }
    }

    fn set_running(&mut self, blob: BlobId, peer: Option<PeerId>, path: PathBuf, started: bool) {
        if let Some(tracked) = self.files.get_mut(&blob) {
            tracked.phase = Phase::Running {
                peer,
                path,
                started,
            };
            if is_visible(tracked.wanted.kind) {
                self.state.running.insert(blob, (0, tracked.wanted.size));
            }
        }
    }

    /// Out of the queue.
    fn take(&mut self, blob: BlobId) -> Option<Tracked> {
        let tracked = self.files.remove(&blob)?;
        if is_visible(tracked.wanted.kind) {
            self.state.remaining -= 1;
            self.state.remaining_bytes -= tracked.wanted.size;
            self.state.running.remove(&blob);
        } else {
            self.state.covers_remaining -= 1;
        }
        Some(tracked)
    }

    fn done(&mut self, blob: BlobId) {
        let already = self
            .state
            .running
            .get(&blob)
            .map_or(0, |(received, _)| *received);
        let Some(tracked) = self.take(blob) else {
            return;
        };
        if !is_visible(tracked.wanted.kind) {
            self.state.covers_done += 1;
            return;
        }
        // Not running: it was here already, nothing was downloaded.
        if matches!(tracked.phase, Phase::Running { .. }) {
            self.state.transferred_bytes += tracked.wanted.size.saturating_sub(already);
            self.state.finished.push(blob);
            let excess = self.state.finished.len().saturating_sub(MAX_FINISHED);
            self.state.finished.drain(..excess);
        }
        self.state.done += 1;
        self.state.done_bytes += tracked.wanted.size;
    }

    fn fail(&mut self, blob: BlobId, reason: String) {
        let Some(tracked) = self.take(blob) else {
            return;
        };
        let visible = is_visible(tracked.wanted.kind);
        if visible && matches!(tracked.phase, Phase::Waiting | Phase::Asking { .. }) {
            self.store.dequeued(&[blob]);
        }
        if !visible || (tracked.sources.as_ref()).is_some_and(|sources| sources.background()) {
            log::debug!("silent/background download of {blob:?} failed: {reason}");
            return;
        }
        self.state.failures.push(FailedFile {
            blob,
            kind: tracked.wanted.kind,
            reason,
        });
        let excess = self.state.failures.len().saturating_sub(MAX_FAILURES);
        self.state.failures.drain(..excess);
        self.state.generation += 1;
    }

    // ---- The store; each change of a row is a new generation -------------

    async fn abandon(&mut self, blob: BlobId, kind: FileKind) {
        self.state.generation += 1;
        self.store.abandon(blob, kind).await;
    }

    /// O(running + failures): the counters are kept as files change phase.
    fn publish(&mut self) {
        self.state.cancelling = !self.stopping.is_empty();
        let state = &self.state;
        self.published.send_if_modified(|published| {
            let changed = published != state;
            if changed {
                *published = state.clone();
            }
            changed
        });
    }
}

/// When verified files are settled together; never, if none wait.
async fn wait_for_batch(at: Option<tokio::time::Instant>) {
    match at {
        Some(at) => tokio::time::sleep_until(at).await,
        None => std::future::pending().await,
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

/// Transfer timings go through the app's logger (logcat on Android).
fn perf_log(message: &str) {
    log::debug!("{message}");
}
