//! Downloads against devices on the simulated network, with real ticket
//! desks, a fake downloader (it copies the file the ticket gives) and an
//! in-memory storage. ADR 0005, sections 4 and 5.

use std::collections::{HashMap, HashSet};
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use tape_core::ops::BlobId;
use tape_downloader::{Downloader, Event, EventSender, Failure, Job, Progress};
use tape_network::PeerId;
use tape_network::sim::{SimConfig, SimNetwork, SimNode};
use tape_transfer::tickets::{self, Request, Response, TicketDesk};
use tape_transfer::{
    DownloadState, Downloads, FileKind, InProgress, MAX_FINISHED, Shelf, Sources, Store,
    TransferFuture, Wanted,
};
use tokio::sync::{Semaphore, mpsc, watch};

const LIBRARY: &str = "music";

fn blob_of(bytes: &[u8]) -> BlobId {
    BlobId(*blake3::hash(bytes).as_bytes())
}

fn song(n: u8) -> Vec<u8> {
    (0..20_000u32).map(|i| (i as u8).wrapping_mul(n)).collect()
}

fn wanted(bytes: &[u8]) -> Wanted {
    Wanted {
        blob: blob_of(bytes),
        kind: FileKind::Audio,
        size: bytes.len() as u64,
    }
}

// ---- A device that serves files -----------------------------------------

struct FolderShelf {
    library: String,
    files: HashMap<BlobId, PathBuf>,
    /// What the library uses; `None`: everything it has.
    used: Option<HashSet<BlobId>>,
    members: Mutex<HashSet<PeerId>>,
}

impl Shelf for FolderShelf {
    fn library(&self) -> String {
        self.library.clone()
    }

    fn offer(&self, blobs: Vec<BlobId>) -> TransferFuture<'_, Vec<(BlobId, Option<String>)>> {
        let offered = blobs
            .into_iter()
            .filter(|blob| self.files.contains_key(blob))
            .filter(|blob| self.used.as_ref().is_none_or(|used| used.contains(blob)))
            .map(|blob| (blob, Some("flac".to_owned())))
            .collect();
        Box::pin(async move { offered })
    }

    fn locate(&self, blob: BlobId) -> TransferFuture<'_, Option<PathBuf>> {
        let path = self.files.get(&blob).cloned();
        Box::pin(async move { path })
    }

    fn is_member(&self, peer: &PeerId) -> bool {
        self.members.lock().unwrap().contains(peer)
    }
}

struct Server {
    shelf: Arc<FolderShelf>,
    desk: Arc<TicketDesk>,
    _dir: tempfile::TempDir,
}

/// A member with these files, for [`LIBRARY`].
fn server(node: &SimNode, files: &[&[u8]], members: &[&str]) -> Server {
    library_server(node, files, members, LIBRARY)
}

/// A member with these files, serving `library`.
fn library_server(node: &SimNode, files: &[&[u8]], members: &[&str], library: &str) -> Server {
    let dir = tempfile::tempdir().unwrap();
    let files = files
        .iter()
        .enumerate()
        .map(|(i, bytes)| {
            let path = dir.path().join(format!("{i}.flac"));
            std::fs::write(&path, bytes).unwrap();
            (blob_of(bytes), path)
        })
        .collect();
    let shelf = Arc::new(FolderShelf {
        library: library.to_owned(),
        files,
        used: None,
        members: Mutex::new(members.iter().map(|m| PeerId::from(*m)).collect()),
    });
    let desk = TicketDesk::new(shelf.clone());
    desk.start_server(node);
    Server {
        shelf,
        desk,
        _dir: dir,
    }
}

// ---- The downloading device ---------------------------------------------

/// Copies what the ticket gives, as a platform downloader would download
/// it. `gate`: jobs wait for a permit; `corrupt`: from these addresses, the
/// bytes are flipped; `failures`: these jobs fail so, at once.
struct FakeDownloader {
    desks: HashMap<SocketAddr, Arc<TicketDesk>>,
    events: EventSender,
    gate: Option<Arc<Semaphore>>,
    corrupt: HashSet<SocketAddr>,
    active: Arc<Mutex<HashMap<BlobId, PathBuf>>>,
    submitted: Mutex<Vec<Job>>,
    /// A cancelled job takes this long to end (a real one finishes its file
    /// operation first).
    cancel_delay: Duration,
    /// `active()` reports unknown, as a platform that cannot be asked.
    active_unknown: bool,
    /// Jobs for these files end so, once let through the gate.
    failures: Mutex<HashMap<BlobId, Failure>>,
    /// What `progress()` reports: the tests set it.
    progress: watch::Sender<Progress>,
}

impl Downloader for FakeDownloader {
    fn submit(&self, jobs: Vec<Job>) {
        for job in jobs {
            if self
                .active
                .lock()
                .unwrap()
                .insert(job.id, job.destination.clone())
                .is_some()
            {
                continue;
            }
            self.submitted.lock().unwrap().push(job.clone());
            let (address, token, blob) = parse(&job.url);
            let desk = self.desks.get(&address).cloned();
            let corrupt = self.corrupt.contains(&address);
            let gate = self.gate.clone();
            let events = self.events.clone();
            let active = Arc::clone(&self.active);
            let failure = self.failures.lock().unwrap().get(&job.id).cloned();
            tokio::spawn(async move {
                // A job set to fail does so at once.
                if failure.is_none()
                    && let Some(gate) = gate
                {
                    gate.acquire().await.unwrap().forget();
                }
                let source = match desk {
                    Some(desk) => desk.redeem(&token, blob).await,
                    None => None,
                };
                let result = match (failure, source) {
                    (Some(failure), _) => Err(failure),
                    (None, None) => Err(Failure::Peer("no such file".to_owned())),
                    (None, Some(source)) => {
                        let mut bytes = std::fs::read(source).unwrap();
                        if corrupt {
                            bytes[0] ^= 1;
                        }
                        std::fs::create_dir_all(job.destination.parent().unwrap()).unwrap();
                        std::fs::write(&job.destination, bytes).unwrap();
                        Ok(())
                    }
                };
                // Cancelled meanwhile: the event was sent by `cancel`.
                if active.lock().unwrap().remove(&job.id).is_none() {
                    return;
                }
                let event = match result {
                    Ok(()) => Event::Finished(job.id),
                    Err(failure) => {
                        let _ = std::fs::remove_file(&job.destination);
                        Event::Failed {
                            id: job.id,
                            failure,
                        }
                    }
                };
                let _ = events.send(event);
            });
        }
    }

    fn cancel(&self, ids: &[BlobId]) {
        for id in ids {
            if let Some(path) = self.active.lock().unwrap().remove(id) {
                let events = self.events.clone();
                let id = *id;
                let delay = self.cancel_delay;
                tokio::spawn(async move {
                    tokio::time::sleep(delay).await;
                    let _ = std::fs::remove_file(path);
                    let _ = events.send(Event::Failed {
                        id,
                        failure: Failure::Cancelled,
                    });
                });
            }
        }
    }

    fn active(&self) -> Option<Vec<BlobId>> {
        if self.active_unknown {
            return None;
        }
        Some(self.active.lock().unwrap().keys().copied().collect())
    }

    fn progress(&self) -> Option<watch::Receiver<Progress>> {
        Some(self.progress.subscribe())
    }
}

/// `https://<address>/t/<token>/<blob>`.
fn parse(url: &str) -> (SocketAddr, String, BlobId) {
    let rest = url.strip_prefix("https://").unwrap();
    let (address, path) = rest.split_once('/').unwrap();
    let (token, blob) = path.strip_prefix("t/").unwrap().split_once('/').unwrap();
    let blob = BlobId::parse_text(&format!("blake3:{blob}")).unwrap();
    (address.parse().unwrap(), token.to_owned(), blob)
}

/// The storage table, in memory, over a real folder.
#[derive(Default)]
struct MemoryStore {
    dir: PathBuf,
    rows: Mutex<HashMap<BlobId, (Row, PathBuf, u64)>>,
    /// How many times every `downloading` row was listed.
    listed: Mutex<usize>,
    verification: Option<(Arc<Semaphore>, Arc<Semaphore>)>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Row {
    Present,
    Downloading,
}

impl MemoryStore {
    fn row(&self, blob: BlobId) -> Option<Row> {
        self.rows.lock().unwrap().get(&blob).map(|(row, _, _)| *row)
    }
}

impl Store for MemoryStore {
    fn absent(&self, wanted: Vec<Wanted>) -> TransferFuture<'_, Vec<Wanted>> {
        let rows = self.rows.lock().unwrap();
        let absent = wanted
            .into_iter()
            .filter(|wanted| !rows.contains_key(&wanted.blob))
            .collect();
        Box::pin(async move { absent })
    }

    fn destination(&self, wanted: &Wanted, extension: Option<&str>) -> PathBuf {
        let name = format!("{}.{}", wanted.blob, extension.unwrap_or("bin"));
        let folder = match wanted.kind {
            FileKind::Audio => "audio",
            FileKind::Artwork => "artwork",
        };
        self.dir.join(folder).join(name)
    }

    fn begin_many<'a>(
        &'a self,
        destinations: &'a [(Wanted, PathBuf)],
    ) -> TransferFuture<'a, Result<Vec<bool>, String>> {
        let mut rows = self.rows.lock().unwrap();
        let claimed = destinations
            .iter()
            .map(|(wanted, path)| {
                if let std::collections::hash_map::Entry::Vacant(entry) = rows.entry(wanted.blob) {
                    entry.insert((Row::Downloading, path.clone(), wanted.size));
                    true
                } else {
                    false
                }
            })
            .collect();
        Box::pin(async move { Ok(claimed) })
    }

    fn verify<'a>(&'a self, row: &'a InProgress) -> TransferFuture<'a, bool> {
        Box::pin(async move {
            if let Some((entered, release)) = &self.verification {
                entered.add_permits(1);
                release.acquire().await.unwrap().forget();
            }
            tape_transfer::is_file_of(&row.path, row.blob, row.size).await
        })
    }

    fn finish_many<'a>(
        &'a self,
        files: &'a [InProgress],
    ) -> TransferFuture<'a, Result<(), String>> {
        let mut rows = self.rows.lock().unwrap();
        for file in files {
            if let Some((row, at, _)) = rows.get_mut(&file.blob)
                && *row == Row::Downloading
                && *at == file.path
            {
                *row = Row::Present;
            }
        }
        Box::pin(async { Ok(()) })
    }

    fn abandon(&self, blob: BlobId, _kind: FileKind) -> TransferFuture<'_, ()> {
        let mut rows = self.rows.lock().unwrap();
        if rows
            .get(&blob)
            .is_some_and(|(row, _, _)| *row == Row::Downloading)
        {
            let (_, path, _) = rows.remove(&blob).unwrap();
            let _ = std::fs::remove_file(path);
        }
        Box::pin(async {})
    }

    fn downloading(&self, blob: BlobId) -> TransferFuture<'_, Option<InProgress>> {
        let row = match self.rows.lock().unwrap().get(&blob) {
            Some((Row::Downloading, path, size)) => Some(InProgress {
                blob,
                kind: kind_of_path(path),
                path: path.clone(),
                size: *size,
            }),
            _ => None,
        };
        Box::pin(async move { row })
    }

    fn in_progress(&self) -> TransferFuture<'_, Vec<InProgress>> {
        *self.listed.lock().unwrap() += 1;
        let rows = self
            .rows
            .lock()
            .unwrap()
            .iter()
            .filter(|(_, (row, _, _))| *row == Row::Downloading)
            .map(|(blob, (_, path, size))| InProgress {
                blob: *blob,
                kind: kind_of_path(path),
                path: path.clone(),
                size: *size,
            })
            .collect();
        Box::pin(async move { rows })
    }
}

fn kind_of_path(path: &Path) -> FileKind {
    if path
        .components()
        .any(|component| component.as_os_str() == "artwork")
    {
        FileKind::Artwork
    } else {
        FileKind::Audio
    }
}

struct Members {
    library: &'static str,
    peers: Vec<PeerId>,
    addresses: HashMap<PeerId, SocketAddr>,
    /// Those reported failing (`member_failed`).
    failed: Mutex<Vec<PeerId>>,
}

impl Sources for Members {
    fn library(&self) -> String {
        self.library.to_owned()
    }

    fn peers(&self) -> Vec<PeerId> {
        self.peers.clone()
    }

    fn address(&self, peer: &PeerId) -> Option<SocketAddr> {
        self.addresses.get(peer).copied()
    }

    fn member_failed(&self, peer: &PeerId) {
        self.failed.lock().unwrap().push(peer.clone());
    }
}

/// The phone, downloading from members on `network`.
struct Phone {
    downloads: Downloads,
    store: Arc<MemoryStore>,
    downloader: Arc<FakeDownloader>,
    members: Arc<Members>,
    _dir: tempfile::TempDir,
}

impl Phone {
    /// Download these files from every member, for [`LIBRARY`].
    async fn request(&self, files: Vec<Wanted>) -> usize {
        self.downloads.request(files, self.members.clone()).await
    }
}

struct Setup<'a> {
    network: &'a SimNetwork,
    members: Vec<(&'a str, &'a Server)>,
    gate: Option<Arc<Semaphore>>,
    corrupt: Vec<&'a str>,
    rows: Vec<(BlobId, Row, PathBuf, u64)>,
    events: Vec<Event>,
    /// Jobs the downloader still runs from before the start.
    active: Vec<(BlobId, PathBuf)>,
    cancel_delay: Duration,
    active_unknown: bool,
    verification: Option<(Arc<Semaphore>, Arc<Semaphore>)>,
}

fn address(n: usize) -> SocketAddr {
    SocketAddr::from(([10, 0, 0, n as u8 + 1], 47474))
}

impl Setup<'_> {
    fn start(self, dir: tempfile::TempDir) -> Phone {
        let node = self.network.add_node("phone");
        let peers: Vec<PeerId> = self
            .members
            .iter()
            .map(|(name, _)| PeerId::from(*name))
            .collect();
        let addresses: HashMap<PeerId, SocketAddr> = peers
            .iter()
            .enumerate()
            .map(|(i, peer)| (peer.clone(), address(i)))
            .collect();
        let desks = self
            .members
            .iter()
            .enumerate()
            .map(|(i, (_, server))| (address(i), Arc::clone(&server.desk)))
            .collect();
        let corrupt = self
            .corrupt
            .iter()
            .map(|name| addresses[&PeerId::from(*name)])
            .collect();
        let (sender, events) = mpsc::unbounded_channel();
        for event in self.events {
            sender.send(event).unwrap();
        }
        let downloader = Arc::new(FakeDownloader {
            desks,
            events: sender,
            gate: self.gate,
            corrupt,
            active: Arc::new(Mutex::new(self.active.into_iter().collect())),
            submitted: Mutex::default(),
            cancel_delay: self.cancel_delay,
            active_unknown: self.active_unknown,
            failures: Mutex::default(),
            progress: watch::Sender::new(Progress::new()),
        });
        let store = Arc::new(MemoryStore {
            dir: dir.path().to_owned(),
            rows: Mutex::new(
                self.rows
                    .into_iter()
                    .map(|(blob, row, path, size)| (blob, (row, path, size)))
                    .collect(),
            ),
            listed: Mutex::default(),
            verification: self.verification,
        });
        let members = Arc::new(Members {
            library: LIBRARY,
            peers,
            addresses,
            failed: Mutex::default(),
        });
        let downloads = Downloads::start(Arc::new(node), downloader.clone(), events, store.clone());
        Phone {
            downloads,
            store,
            downloader,
            members,
            _dir: dir,
        }
    }
}

fn setup<'a>(network: &'a SimNetwork, members: Vec<(&'a str, &'a Server)>) -> Setup<'a> {
    Setup {
        network,
        members,
        gate: None,
        corrupt: Vec::new(),
        rows: Vec::new(),
        events: Vec::new(),
        active: Vec::new(),
        cancel_delay: Duration::ZERO,
        active_unknown: false,
        verification: None,
    }
}

/// Once nothing is queued (after a request: the state shows what it queued
/// when it returns).
async fn idle(downloads: &Downloads) -> DownloadState {
    until(downloads, DownloadState::is_idle).await
}

async fn until(downloads: &Downloads, done: impl Fn(&DownloadState) -> bool) -> DownloadState {
    let mut state = downloads.state();
    tokio::time::timeout(Duration::from_secs(10), async {
        state.wait_for(|state| done(state)).await.unwrap().clone()
    })
    .await
    .expect("never came")
}

async fn eventually(what: &str, condition: impl Fn() -> bool) {
    let started = std::time::Instant::now();
    while !condition() {
        assert!(started.elapsed() < Duration::from_secs(5), "{what}");
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}

fn network() -> SimNetwork {
    SimNetwork::new(7, SimConfig::RELIABLE)
}

const MEMBERS: &[&str] = &["phone", "laptop", "tablet"];

// ---- Tests --------------------------------------------------------------

#[tokio::test]
async fn a_batch_is_downloaded_checked_and_kept() {
    let network = network();
    let songs = [song(1), song(2), song(3)];
    let laptop = server(
        &network.add_node("laptop"),
        &[&songs[0], &songs[1], &songs[2]],
        MEMBERS,
    );
    let phone = setup(&network, vec![("laptop", &laptop)]).start(tempfile::tempdir().unwrap());

    let queued = phone
        .request(songs.iter().map(|s| wanted(s)).collect())
        .await;
    assert_eq!(queued, 3);
    let state = idle(&phone.downloads).await;
    assert_eq!((state.done, state.failures.len()), (3, 0));
    assert_eq!(
        state.done_bytes,
        songs.iter().map(|s| s.len() as u64).sum::<u64>()
    );
    assert_eq!((state.remaining_bytes, state.running.len()), (0, 0));
    for song in &songs {
        let blob = blob_of(song);
        assert_eq!(phone.store.row(blob), Some(Row::Present));
        let (_, path, _) = phone.store.rows.lock().unwrap()[&blob].clone();
        assert_eq!(std::fs::read(path).unwrap(), *song);
    }
    // One ticket for the three, with the member's extension.
    let submitted = phone.downloader.submitted.lock().unwrap().clone();
    let tokens: HashSet<String> = submitted.iter().map(|job| parse(&job.url).1).collect();
    assert_eq!(tokens.len(), 1);
    assert!(
        submitted
            .iter()
            .all(|job| job.destination.extension().unwrap() == "flac")
    );
}

#[tokio::test]
async fn files_here_or_being_downloaded_are_not_requested_again() {
    let network = network();
    let songs = [song(1), song(2)];
    let laptop = server(
        &network.add_node("laptop"),
        &[&songs[0], &songs[1]],
        MEMBERS,
    );
    let mut phone = setup(&network, vec![("laptop", &laptop)]);
    phone.rows = vec![(blob_of(&songs[0]), Row::Present, PathBuf::from("/x"), 1)];
    let gate = Arc::new(Semaphore::new(0));
    phone.gate = Some(gate.clone());
    let phone = phone.start(tempfile::tempdir().unwrap());

    let all = || songs.iter().map(|s| wanted(s)).collect::<Vec<_>>();
    assert_eq!(phone.request(all()).await, 1);
    // Asked again while it downloads: nothing more.
    assert_eq!(phone.request(all()).await, 0);
    gate.add_permits(10);
    let state = idle(&phone.downloads).await;
    assert_eq!((state.done, state.failures.len()), (1, 0));
    assert_eq!(phone.downloader.submitted.lock().unwrap().len(), 1);
}

#[tokio::test]
async fn members_are_asked_in_turn() {
    let network = network();
    let (one, two, three) = (song(1), song(2), song(3));
    // The laptop has one song, the tablet the other two; the desktop is
    // unreachable.
    let laptop = server(&network.add_node("laptop"), &[&one], MEMBERS);
    let tablet = server(&network.add_node("tablet"), &[&two, &three], MEMBERS);
    let desktop = server(&network.add_node("desktop"), &[&one, &two, &three], &[]);
    network.partition(&PeerId::from("phone"), &PeerId::from("desktop"));
    let phone = setup(
        &network,
        vec![
            ("desktop", &desktop),
            ("laptop", &laptop),
            ("tablet", &tablet),
        ],
    )
    .start(tempfile::tempdir().unwrap());

    phone
        .request(vec![wanted(&one), wanted(&two), wanted(&three)])
        .await;
    let state = idle(&phone.downloads).await;
    assert_eq!(
        (state.done, state.failures.len()),
        (3, 0),
        "{:?}",
        state.failures
    );
}

#[tokio::test]
async fn a_wrong_file_is_never_kept() {
    let network = network();
    let (one, two) = (song(1), song(2));
    let laptop = server(&network.add_node("laptop"), &[&one, &two], MEMBERS);
    let tablet = server(&network.add_node("tablet"), &[&one], MEMBERS);
    let mut phone = setup(&network, vec![("laptop", &laptop), ("tablet", &tablet)]);
    phone.corrupt = vec!["laptop"];
    let phone = phone.start(tempfile::tempdir().unwrap());

    phone.request(vec![wanted(&one), wanted(&two)]).await;
    let state = idle(&phone.downloads).await;
    // The tablet had the right one; nobody had a right copy of the other.
    assert_eq!((state.done, state.failures.len()), (1, 1));
    assert_eq!(phone.store.row(blob_of(&one)), Some(Row::Present));
    assert_eq!(phone.store.row(blob_of(&two)), None);
    // The reason is the last member's: the tablet did not have it.
    assert_eq!(state.failures[0].blob, blob_of(&two));
    let audio = phone.store.dir.join("audio");
    assert_eq!(std::fs::read_dir(audio).unwrap().count(), 1);
}

#[tokio::test]
async fn without_members_a_batch_fails_at_once() {
    let network = network();
    let phone = setup(&network, vec![]).start(tempfile::tempdir().unwrap());
    phone.request(vec![wanted(&song(1))]).await;
    let state = idle(&phone.downloads).await;
    assert_eq!((state.done, state.failures.len()), (0, 1));
    assert_eq!(state.failures[0].reason, "no device to download from");
}

/// The app's own requests (covers) are asked again at each sync: their
/// failures are not shown, and a later request is not refused for them.
#[tokio::test]
async fn a_background_request_fails_silently_and_can_be_asked_again() {
    struct Background(Arc<Members>);
    impl Sources for Background {
        fn library(&self) -> String {
            self.0.library()
        }
        fn peers(&self) -> Vec<PeerId> {
            self.0.peers()
        }
        fn address(&self, peer: &PeerId) -> Option<SocketAddr> {
            self.0.address(peer)
        }
        fn background(&self) -> bool {
            true
        }
    }
    let network = network();
    let one = song(1);
    let laptop = server(&network.add_node("laptop"), &[&one], MEMBERS);
    let phone = setup(&network, vec![("laptop", &laptop)]).start(tempfile::tempdir().unwrap());
    let background = Arc::new(Background(phone.members.clone()));
    // Nobody has the file.
    assert_eq!(
        (phone.downloads)
            .request(vec![wanted(&song(2))], background.clone())
            .await,
        1
    );
    // The transfer fails.
    phone
        .downloader
        .failures
        .lock()
        .unwrap()
        .insert(blob_of(&one), Failure::Peer("cut short".into()));
    assert_eq!(
        (phone.downloads)
            .request(vec![wanted(&one)], background.clone())
            .await,
        1
    );
    let state = idle(&phone.downloads).await;
    assert_eq!((state.done, state.failures.len()), (0, 0));
    assert_eq!(phone.store.rows.lock().unwrap().len(), 0);

    // Asked again at the next sync, it comes.
    phone.downloader.failures.lock().unwrap().clear();
    assert_eq!(
        (phone.downloads)
            .request(vec![wanted(&one)], background)
            .await,
        1
    );
    let state = idle(&phone.downloads).await;
    assert_eq!((state.done, state.failures.len()), (1, 0));
}

#[tokio::test]
async fn cancelling_stops_only_the_files_named_and_deletes_what_they_started() {
    let network = network();
    let (one, two, three) = (song(1), song(2), song(3));
    let laptop = server(&network.add_node("laptop"), &[&one, &two, &three], MEMBERS);
    let mut phone = setup(&network, vec![("laptop", &laptop)]);
    let gate = Arc::new(Semaphore::new(0));
    phone.gate = Some(gate.clone());
    let phone = phone.start(tempfile::tempdir().unwrap());

    phone
        .request(vec![wanted(&one), wanted(&two), wanted(&three)])
        .await;
    until(&phone.downloads, |state| state.running.len() == 3).await;
    phone.downloads.cancel(vec![blob_of(&one)]).await;
    let state = phone.downloads.state().borrow().clone();
    assert_eq!(state.remaining, 2);
    assert_eq!(state.remaining_bytes, (two.len() + three.len()) as u64);
    assert!(!state.running.contains_key(&blob_of(&one)));
    // Its row goes once the cancelled job has ended; the others run on.
    eventually("row never removed", || {
        phone.store.row(blob_of(&one)).is_none()
    })
    .await;
    assert_eq!(phone.store.row(blob_of(&two)), Some(Row::Downloading));

    phone.downloads.cancel_all().await;
    assert!(phone.downloads.state().borrow().is_idle());
    eventually("rows never removed", || {
        phone.store.row(blob_of(&two)).is_none() && phone.store.row(blob_of(&three)).is_none()
    })
    .await;
    assert_eq!(phone.downloader.active(), Some(vec![]));
    // Nothing failed: cancelling is no failure.
    assert!(phone.downloads.state().borrow().failures.is_empty());

    // Asked again once the queue was empty: the counts start anew.
    gate.add_permits(10);
    assert_eq!(phone.request(vec![wanted(&one)]).await, 1);
    let state = idle(&phone.downloads).await;
    assert_eq!((state.done, state.done_bytes), (1, one.len() as u64));
    assert_eq!(phone.store.row(blob_of(&one)), Some(Row::Present));
}

#[tokio::test]
async fn cancel_during_verification_keeps_the_engine_responsive_and_never_finishes() {
    let network = network();
    let song = song(1);
    let laptop = server(&network.add_node("laptop"), &[&song], MEMBERS);
    let mut phone = setup(&network, vec![("laptop", &laptop)]);
    let entered = Arc::new(Semaphore::new(0));
    let release = Arc::new(Semaphore::new(0));
    phone.verification = Some((entered.clone(), release.clone()));
    let phone = phone.start(tempfile::tempdir().unwrap());

    assert_eq!(phone.request(vec![wanted(&song)]).await, 1);
    tokio::time::timeout(Duration::from_secs(5), entered.acquire())
        .await
        .unwrap()
        .unwrap()
        .forget();
    tokio::time::timeout(Duration::from_secs(5), phone.downloads.cancel_all())
        .await
        .unwrap();
    let blob = blob_of(&song);
    assert_eq!(phone.store.row(blob), Some(Row::Downloading));
    release.add_permits(1);
    until(&phone.downloads, |state| !state.cancelling).await;
    assert_eq!(phone.store.row(blob), None);
    assert_eq!(phone.downloads.state().borrow().done, 0);
}

#[tokio::test]
async fn leftovers_are_settled_by_their_content_at_start() {
    let network = network();
    let dir = tempfile::tempdir().unwrap();
    let (right, wrong, gone) = (song(1), song(2), song(3));
    let right_path = dir.path().join("right.flac");
    let wrong_path = dir.path().join("wrong.flac");
    std::fs::write(&right_path, &right).unwrap();
    std::fs::write(&wrong_path, b"half of it").unwrap();
    let mut phone = setup(&network, vec![]);
    phone.rows = vec![
        (
            blob_of(&right),
            Row::Downloading,
            right_path.clone(),
            right.len() as u64,
        ),
        (
            blob_of(&wrong),
            Row::Downloading,
            wrong_path.clone(),
            wrong.len() as u64,
        ),
        (
            blob_of(&gone),
            Row::Downloading,
            dir.path().join("gone.flac"),
            gone.len() as u64,
        ),
    ];
    let phone = phone.start(dir);
    let started = std::time::Instant::now();
    while !phone.store.in_progress().await.is_empty() {
        assert!(started.elapsed() < Duration::from_secs(5), "never settled");
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    assert_eq!(phone.store.row(blob_of(&right)), Some(Row::Present));
    assert_eq!(phone.store.row(blob_of(&wrong)), None);
    assert!(!wrong_path.exists());
    assert_eq!(phone.store.row(blob_of(&gone)), None);
    assert!(right_path.exists());
}

#[tokio::test]
async fn leftovers_are_not_settled_when_the_downloader_state_is_unknown() {
    // active() could not be asked: settling would delete live downloads,
    // so every row and file is left exactly as it was.
    let network = network();
    let dir = tempfile::tempdir().unwrap();
    let cut = song(2);
    let path = dir.path().join("cut.flac");
    std::fs::write(&path, b"half of it").unwrap();
    let mut phone = setup(&network, vec![]);
    phone.active_unknown = true;
    phone.rows = vec![(
        blob_of(&cut),
        Row::Downloading,
        path.clone(),
        cut.len() as u64,
    )];
    let phone = phone.start(dir);
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert_eq!(phone.store.row(blob_of(&cut)), Some(Row::Downloading));
    assert_eq!(phone.store.in_progress().await.len(), 1);
    assert!(path.exists());
}

#[tokio::test]
async fn each_request_is_asked_of_its_own_members_for_its_own_library() {
    let network = network();
    let (song_one, episode) = (song(1), song(2));
    // Both have both files; each serves one library only.
    let laptop = library_server(
        &network.add_node("laptop"),
        &[&song_one, &episode],
        MEMBERS,
        "music",
    );
    let tablet = library_server(
        &network.add_node("tablet"),
        &[&song_one, &episode],
        MEMBERS,
        "podcasts",
    );
    let phone = setup(&network, vec![("laptop", &laptop), ("tablet", &tablet)])
        .start(tempfile::tempdir().unwrap());
    let sources = |library, member: &str| {
        let peer = PeerId::from(member);
        Arc::new(Members {
            library,
            addresses: [(peer.clone(), phone.members.addresses[&peer])].into(),
            peers: vec![peer],
            failed: Mutex::default(),
        })
    };

    let (music, podcasts) = (sources("music", "laptop"), sources("podcasts", "tablet"));
    let (asked_music, asked_podcasts) = tokio::join!(
        phone.downloads.request(vec![wanted(&song_one)], music),
        phone.downloads.request(vec![wanted(&episode)], podcasts),
    );
    assert_eq!((asked_music, asked_podcasts), (1, 1));
    let state = idle(&phone.downloads).await;
    // A library asked of a device that serves another would be refused.
    assert_eq!((state.done, state.failures.len()), (2, 0), "{state:?}");
    let submitted = phone.downloader.submitted.lock().unwrap().clone();
    let from = |bytes: &[u8]| {
        let job = submitted
            .iter()
            .find(|job| job.id == blob_of(bytes))
            .unwrap();
        parse(&job.url).0
    };
    let address = |member: &str| phone.members.addresses[&PeerId::from(member)];
    assert_eq!(from(&song_one), address("laptop"));
    assert_eq!(from(&episode), address("tablet"));
}

#[tokio::test]
async fn a_download_that_ended_while_the_app_was_away_is_taken_in() {
    // A mobile system finished it; the event comes at the next start, and
    // the downloader still lists it until then.
    let network = network();
    let dir = tempfile::tempdir().unwrap();
    let done = song(4);
    let path = dir.path().join("done.flac");
    std::fs::write(&path, &done).unwrap();
    let mut phone = setup(&network, vec![]);
    phone.rows = vec![(blob_of(&done), Row::Downloading, path, done.len() as u64)];
    phone.events = vec![Event::Finished(blob_of(&done))];
    let phone = phone.start(dir);
    let started = std::time::Instant::now();
    while phone.store.row(blob_of(&done)) != Some(Row::Present) {
        assert!(started.elapsed() < Duration::from_secs(5), "never taken in");
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}

#[tokio::test]
async fn a_replayed_event_settles_its_own_file_only() {
    // A mobile system replays outcomes after a crash: one for a file still
    // recorded downloading (nothing was settled at start: the downloader
    // could not be asked), one for a file the device never had.
    let network = network();
    let dir = tempfile::tempdir().unwrap();
    let (done, other) = (song(4), song(5));
    let done_path = dir.path().join("done.flac");
    let other_path = dir.path().join("other.flac");
    std::fs::write(&done_path, &done).unwrap();
    std::fs::write(&other_path, b"part of it").unwrap();
    let mut phone = setup(&network, vec![]);
    phone.active_unknown = true;
    phone.rows = vec![
        (
            blob_of(&done),
            Row::Downloading,
            done_path,
            done.len() as u64,
        ),
        (
            blob_of(&other),
            Row::Downloading,
            other_path.clone(),
            other.len() as u64,
        ),
    ];
    phone.events = vec![
        Event::Failed {
            id: blob_of(&song(6)),
            failure: Failure::Cancelled,
        },
        Event::Finished(blob_of(&done)),
    ];
    let phone = phone.start(dir);
    eventually("never taken in", || {
        phone.store.row(blob_of(&done)) == Some(Row::Present)
    })
    .await;
    // The other row is left as it was, and no event listed every row.
    assert_eq!(phone.store.row(blob_of(&other)), Some(Row::Downloading));
    assert!(other_path.exists());
    assert_eq!(*phone.store.listed.lock().unwrap(), 0);
    assert!(phone.downloads.state().borrow().failures.is_empty());
}

// ---- The ticket desk ----------------------------------------------------

#[tokio::test]
async fn tickets_cover_the_library_and_are_checked_at_every_download() {
    let network = network();
    let laptop = network.add_node("laptop");
    let phone = network.add_node("phone");
    let (used, other) = (song(1), song(2));
    let served = server(&laptop, &[&used, &other], MEMBERS);
    // The other song belongs to another library of the laptop.
    let shelf = Arc::new(FolderShelf {
        library: LIBRARY.to_owned(),
        files: served.shelf.files.clone(),
        used: Some([blob_of(&used)].into()),
        members: Mutex::new(MEMBERS.iter().map(|m| PeerId::from(*m)).collect()),
    });
    let desk = TicketDesk::new(shelf.clone());
    let me = PeerId::from("phone");

    let Response::Granted { token, files } = desk
        .issue(
            &me,
            Request {
                library: LIBRARY.into(),
                blobs: vec![blob_of(&used), blob_of(&other)],
            },
        )
        .await
    else {
        panic!("no ticket");
    };
    assert_eq!(files, vec![(blob_of(&used), Some("flac".to_owned()))]);
    assert!(desk.redeem(&token, blob_of(&used)).await.is_some());
    // Not for a file it does not cover, nor with another token.
    assert!(desk.redeem(&token, blob_of(&other)).await.is_none());
    assert!(desk.redeem("forged", blob_of(&used)).await.is_none());
    // Not once its requester is no longer a member.
    shelf.members.lock().unwrap().remove(&me);
    assert!(desk.redeem(&token, blob_of(&used)).await.is_none());
    // Not for another library, nor to a stranger.
    let ask = |library: &str| Request {
        library: library.into(),
        blobs: vec![blob_of(&used)],
    };
    assert_eq!(desk.issue(&me, ask("other")).await, Response::WrongLibrary);
    assert!(matches!(
        desk.issue(&me, ask(LIBRARY)).await,
        Response::BadRequest(_)
    ));

    // Over the network, as a device asks.
    let ticket = tickets::ask(&phone, &PeerId::from("laptop"), LIBRARY, &[blob_of(&used)])
        .await
        .unwrap();
    assert_eq!(ticket.files.len(), 1);
}

#[tokio::test]
async fn a_ticket_expires() {
    let network = network();
    let laptop = network.add_node("laptop");
    let used = song(1);
    let served = server(&laptop, &[&used], MEMBERS);
    let desk = TicketDesk::with_lifetime(served.shelf.clone(), Duration::from_millis(50));
    let Response::Granted { token, .. } = desk
        .issue(
            &PeerId::from("phone"),
            Request {
                library: LIBRARY.into(),
                blobs: vec![blob_of(&used)],
            },
        )
        .await
    else {
        panic!("no ticket");
    };
    assert!(desk.redeem(&token, blob_of(&used)).await.is_some());
    tokio::time::sleep(Duration::from_millis(80)).await;
    assert!(desk.redeem(&token, blob_of(&used)).await.is_none());
}

#[tokio::test]
async fn a_download_running_at_start_is_shown_and_can_be_cancelled() {
    // A mobile system still runs a job from before the restart.
    let network = network();
    let dir = tempfile::tempdir().unwrap();
    let running = song(5);
    let path = dir.path().join("running.flac");
    std::fs::write(&path, b"part of it").unwrap();
    let mut phone = setup(&network, vec![]);
    phone.rows = vec![(
        blob_of(&running),
        Row::Downloading,
        path.clone(),
        running.len() as u64,
    )];
    phone.active = vec![(blob_of(&running), path.clone())];
    let phone = phone.start(dir);
    let state = until(&phone.downloads, |state| state.running.len() == 1).await;
    assert_eq!(state.running[&blob_of(&running)], (0, running.len() as u64));
    assert_eq!(state.remaining_bytes, running.len() as u64);
    phone.downloads.cancel(vec![blob_of(&running)]).await;
    assert!(phone.downloads.state().borrow().is_idle());
    eventually("never removed", || {
        phone.store.row(blob_of(&running)).is_none()
    })
    .await;
    assert!(!path.exists());
}

#[tokio::test]
async fn a_file_imported_while_its_ticket_was_asked_is_not_downloaded() {
    let network = network();
    let one = song(1);
    let laptop = server(&network.add_node("laptop"), &[&one], MEMBERS);
    let phone = setup(&network, vec![("laptop", &laptop)]).start(tempfile::tempdir().unwrap());
    // Imported meanwhile: the row is the user's file when the ticket comes.
    phone.store.rows.lock().unwrap().insert(
        blob_of(&one),
        (
            Row::Present,
            PathBuf::from("/music/one.flac"),
            one.len() as u64,
        ),
    );
    // `absent` saw it present: requested anyway, as if just before.
    let state = {
        phone.request(vec![wanted(&one)]).await;
        phone.downloads.state().borrow().clone()
    };
    assert_eq!(
        (state.remaining, state.done),
        (0, 0),
        "a file here is not even queued"
    );
    assert!(phone.downloader.submitted.lock().unwrap().is_empty());
    assert_eq!(
        phone.store.rows.lock().unwrap()[&blob_of(&one)].1,
        PathBuf::from("/music/one.flac")
    );
}

#[tokio::test]
async fn an_answer_to_a_request_made_before_a_cancel_is_not_taken_for_a_new_one() {
    // The member answers the first request, with a refusal, only once the
    // second one waits: the second must not be failed by it.
    let network = network();
    let one = song(1);
    let node = network.add_node("laptop");
    let real = server(&network.add_node("spare"), &[&one], MEMBERS);
    let mut incoming = tape_network::Network::listen(&node, tickets::PROTOCOL);
    let desk = Arc::clone(&real.desk);
    tokio::spawn(async move {
        let first = incoming.recv().await.unwrap();
        let second = incoming.recv().await.unwrap();
        first.respond(Response::BadRequest("too late".into()).encode().unwrap());
        tokio::time::sleep(Duration::from_millis(50)).await;
        let request = Request::decode(second.payload()).unwrap();
        let granted = desk.issue(&PeerId::from("phone"), request).await;
        second.respond(granted.encode().unwrap());
    });
    // The fake downloader reaches the laptop's address through the spare's
    // desk, which has the file.
    let laptop_view = Server {
        shelf: Arc::clone(&real.shelf),
        desk: Arc::clone(&real.desk),
        _dir: tempfile::tempdir().unwrap(),
    };
    let phone = setup(&network, vec![("laptop", &laptop_view)]).start(tempfile::tempdir().unwrap());

    phone.request(vec![wanted(&one)]).await;
    phone.downloads.cancel_all().await;
    phone.request(vec![wanted(&one)]).await;
    let state = idle(&phone.downloads).await;
    assert_eq!(
        (state.done, state.failures.len()),
        (1, 0),
        "{:?}",
        state.failures
    );
}

#[tokio::test]
async fn the_oldest_tickets_go_first_and_a_file_gone_is_not_sent() {
    let network = network();
    let laptop = network.add_node("laptop");
    let used = song(1);
    let served = server(&laptop, &[&used], MEMBERS);
    let me = PeerId::from("phone");
    let ask = || Request {
        library: LIBRARY.into(),
        blobs: vec![blob_of(&used)],
    };
    let token = |response: Response| match response {
        Response::Granted { token, .. } => token,
        other => panic!("{other:?}"),
    };
    let first = token(served.desk.issue(&me, ask()).await);
    for _ in 0..1_024 {
        served.desk.issue(&me, ask()).await;
    }
    // Over the limit: the oldest went.
    assert!(served.desk.redeem(&first, blob_of(&used)).await.is_none());
    let last = token(served.desk.issue(&me, ask()).await);
    assert!(served.desk.redeem(&last, blob_of(&used)).await.is_some());

    // The file is gone from the shelf after the ticket was given.
    let gone = Arc::new(FolderShelf {
        library: LIBRARY.to_owned(),
        files: HashMap::new(),
        used: None,
        members: Mutex::new(MEMBERS.iter().map(|m| PeerId::from(*m)).collect()),
    });
    let desk = TicketDesk::new(Arc::new(DelegateShelf {
        offer_from: Arc::clone(&served.shelf),
        locate_from: gone,
    }));
    let token = token(desk.issue(&me, ask()).await);
    assert!(desk.redeem(&token, blob_of(&used)).await.is_none());
}

/// Offers what one shelf has, finds files on another: a file that went
/// away between the ticket and the download.
struct DelegateShelf {
    offer_from: Arc<FolderShelf>,
    locate_from: Arc<FolderShelf>,
}

impl Shelf for DelegateShelf {
    fn library(&self) -> String {
        self.offer_from.library()
    }

    fn offer(&self, blobs: Vec<BlobId>) -> TransferFuture<'_, Vec<(BlobId, Option<String>)>> {
        self.offer_from.offer(blobs)
    }

    fn locate(&self, blob: BlobId) -> TransferFuture<'_, Option<PathBuf>> {
        self.locate_from.locate(blob)
    }

    fn is_member(&self, peer: &PeerId) -> bool {
        self.offer_from.is_member(peer)
    }
}

#[tokio::test]
async fn a_file_asked_again_while_its_cancelled_download_ends_is_downloaded_after() {
    let network = network();
    let one = song(1);
    let laptop = server(&network.add_node("laptop"), &[&one], MEMBERS);
    let mut phone = setup(&network, vec![("laptop", &laptop)]);
    let gate = Arc::new(Semaphore::new(0));
    phone.gate = Some(gate.clone());
    phone.cancel_delay = Duration::from_millis(200);
    let phone = phone.start(tempfile::tempdir().unwrap());

    phone.request(vec![wanted(&one)]).await;
    until(&phone.downloads, |state| state.running.len() == 1).await;
    phone.downloads.cancel_all().await;
    // Asked again before the cancelled job has ended: kept, not dropped.
    gate.add_permits(10);
    assert_eq!(phone.request(vec![wanted(&one)]).await, 1);
    let state = idle(&phone.downloads).await;
    assert_eq!(
        (state.done, state.failures.len()),
        (1, 0),
        "{:?}",
        state.failures
    );
    assert_eq!(phone.store.row(blob_of(&one)), Some(Row::Present));
    assert_eq!(phone.downloader.submitted.lock().unwrap().len(), 2);
}

// ---- Whose side failed (ADR 0005, section 4) ------------------------------

#[tokio::test]
async fn a_failure_leads_to_another_member_only_when_the_peer_failed() {
    let network = network();
    let (local, cancelled, peer) = (song(1), song(2), song(3));
    let all: [&[u8]; 3] = [&local, &cancelled, &peer];
    let laptop = server(&network.add_node("laptop"), &all, MEMBERS);
    let tablet = server(&network.add_node("tablet"), &all, MEMBERS);
    let phone = setup(&network, vec![("laptop", &laptop), ("tablet", &tablet)])
        .start(tempfile::tempdir().unwrap());
    phone.downloader.failures.lock().unwrap().extend([
        (blob_of(&local), Failure::Local("cannot write".into())),
        (blob_of(&cancelled), Failure::Cancelled),
        (blob_of(&peer), Failure::Peer("cut short".into())),
    ]);

    phone
        .request(vec![wanted(&local), wanted(&cancelled), wanted(&peer)])
        .await;
    let state = idle(&phone.downloads).await;
    let submitted = |song: &[u8]| {
        (phone.downloader.submitted.lock().unwrap().iter())
            .filter(|job| job.id == blob_of(song))
            .count()
    };
    // This device's failure: failed at once, no member blamed.
    // A cancellation by the system: dropped, nothing shown.
    // The peer's: each member tried once, each reported.
    assert_eq!(
        (submitted(&local), submitted(&cancelled), submitted(&peer)),
        (1, 1, 2)
    );
    let reasons: HashMap<BlobId, String> = (state.failures.iter())
        .map(|failure| (failure.blob, failure.reason.clone()))
        .collect();
    assert_eq!(
        reasons,
        HashMap::from([
            (blob_of(&local), "cannot write".to_owned()),
            (blob_of(&peer), "cut short".to_owned()),
        ])
    );
    assert_eq!(
        *phone.members.failed.lock().unwrap(),
        vec![PeerId::from("laptop"), PeerId::from("tablet")]
    );
    assert_eq!((state.done, state.remaining_bytes), (0, 0));
    for song in all {
        assert_eq!(phone.store.row(blob_of(song)), None);
    }
}

#[tokio::test]
async fn an_idle_only_request_cannot_join_a_running_batch() {
    let network = network();
    let (one, two) = (song(1), song(2));
    let laptop = server(&network.add_node("laptop"), &[&one, &two], MEMBERS);
    let mut phone = setup(&network, vec![("laptop", &laptop)]);
    phone.gate = Some(Arc::new(Semaphore::new(0)));
    let phone = phone.start(tempfile::tempdir().unwrap());

    assert!(
        phone
            .downloads
            .request_if_idle(vec![wanted(&one)], phone.members.clone())
            .await
    );
    until(&phone.downloads, |state| !state.running.is_empty()).await;
    assert!(
        !phone
            .downloads
            .request_if_idle(vec![wanted(&two)], phone.members.clone())
            .await
    );
    assert_eq!(phone.downloads.state().borrow().remaining, 1);
}

#[tokio::test]
async fn a_full_disk_pauses_the_queue_until_the_next_request() {
    let network = network();
    let (full, two, three, four) = (song(1), song(2), song(3), song(4));
    let laptop = server(
        &network.add_node("laptop"),
        &[&full, &two, &three, &four],
        MEMBERS,
    );
    let mut phone = setup(&network, vec![("laptop", &laptop)]);
    let gate = Arc::new(Semaphore::new(0));
    phone.gate = Some(gate.clone());
    let phone = phone.start(tempfile::tempdir().unwrap());
    phone
        .downloader
        .failures
        .lock()
        .unwrap()
        .insert(blob_of(&full), Failure::NoSpace);
    let songs = || vec![wanted(&full), wanted(&two), wanted(&three)];

    phone.request(songs()).await;
    // The others were running: stopped, and their files deleted; all three
    // stay queued, nothing failed.
    let state = until(&phone.downloads, |state| state.paused.is_some()).await;
    assert_eq!(state.paused.as_deref(), Some(tape_transfer::NO_SPACE));
    assert_eq!((state.remaining, state.failures.len()), (3, 0));
    eventually("the running downloads never stopped", || {
        phone.downloader.active() == Some(vec![])
            && [&full, &two, &three]
                .iter()
                .all(|song| phone.store.row(blob_of(song)).is_none())
    })
    .await;
    assert!(phone.downloads.state().borrow().running.is_empty());
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert_eq!(phone.downloader.submitted.lock().unwrap().len(), 3);

    // Space freed. Asked for what is queued already: still paused.
    phone.downloader.failures.lock().unwrap().clear();
    gate.add_permits(10);
    assert_eq!(phone.request(songs()).await, 0);
    tokio::time::sleep(Duration::from_millis(100)).await;
    let state = phone.downloads.state().borrow().clone();
    assert!(state.paused.is_some());
    assert_eq!(phone.downloader.submitted.lock().unwrap().len(), 3);
    assert!(
        !phone
            .downloads
            .request_if_idle(vec![wanted(&four)], phone.members.clone())
            .await
    );
    assert!(phone.downloads.state().borrow().paused.is_some());
    assert_eq!(phone.downloads.state().borrow().remaining, 3);
    // Asked for one more file: resumed, all of them.
    assert_eq!(phone.request(vec![wanted(&four)]).await, 1);
    let state = idle(&phone.downloads).await;
    assert_eq!((state.done, state.paused), (4, None));
    assert_eq!(phone.store.row(blob_of(&full)), Some(Row::Present));
}

#[tokio::test]
async fn the_counters_follow_the_queue_and_the_bytes_received() {
    let network = network();
    let (one, two) = (song(1), song(2));
    let laptop = server(&network.add_node("laptop"), &[&one, &two], MEMBERS);
    let mut phone = setup(&network, vec![("laptop", &laptop)]);
    let gate = Arc::new(Semaphore::new(0));
    phone.gate = Some(gate.clone());
    let phone = phone.start(tempfile::tempdir().unwrap());
    let size = |song: &[u8]| song.len() as u64;

    phone.request(vec![wanted(&one), wanted(&two)]).await;
    let state = until(&phone.downloads, |state| state.running.len() == 2).await;
    assert_eq!(state.remaining, 2);
    assert_eq!(state.remaining_bytes, size(&one) + size(&two));
    assert_eq!(state.running[&blob_of(&one)], (0, size(&one)));
    let begun = state.generation;
    assert!(begun > 0, "beginning a download changes its row");

    phone
        .downloader
        .progress
        .send_replace(Progress::from([(blob_of(&one), 500)]));
    until(&phone.downloads, |state| {
        state.running.get(&blob_of(&one)) == Some(&(500, size(&one)))
    })
    .await;

    gate.add_permits(1);
    let state = until(&phone.downloads, |state| state.done == 1).await;
    assert_eq!((state.remaining, state.running.len()), (1, 1));
    let (finished, left) = if state.running.contains_key(&blob_of(&one)) {
        (&two, &one)
    } else {
        (&one, &two)
    };
    assert_eq!(state.done_bytes, size(finished));
    assert_eq!(state.remaining_bytes, size(left));
    assert!(state.generation > begun);
}

#[tokio::test]
async fn a_file_asked_for_again_leaves_the_failures() {
    let network = network();
    let one = song(1);
    let laptop = server(&network.add_node("laptop"), &[&one], MEMBERS);
    let mut phone = setup(&network, vec![("laptop", &laptop)]);
    let gate = Arc::new(Semaphore::new(0));
    phone.gate = Some(gate.clone());
    let phone = phone.start(tempfile::tempdir().unwrap());
    phone
        .downloader
        .failures
        .lock()
        .unwrap()
        .insert(blob_of(&one), Failure::Local("cannot write".into()));

    phone.request(vec![wanted(&one)]).await;
    let failed = until(&phone.downloads, |state| state.failures.len() == 1).await;
    phone.downloader.failures.lock().unwrap().clear();
    phone.request(vec![wanted(&one)]).await;
    let state = phone.downloads.state().borrow().clone();
    assert!(state.failures.is_empty());
    assert!(state.generation > failed.generation);
    assert_eq!(state.remaining, 1);
    gate.add_permits(10);
    assert_eq!(idle(&phone.downloads).await.done, 1);

    // The failures the user saw are forgotten.
    phone.downloads.cancel_all().await;
    let two = song(2);
    phone.request(vec![wanted(&two)]).await;
    until(&phone.downloads, |state| state.failures.len() == 1).await;
    phone.downloads.clear_failures();
    until(&phone.downloads, |state| state.failures.is_empty()).await;
}

fn cover(bytes: &[u8]) -> Wanted {
    Wanted {
        blob: blob_of(bytes),
        kind: FileKind::Artwork,
        size: bytes.len() as u64,
    }
}

#[tokio::test]
async fn the_audio_files_downloaded_last_are_listed_as_finished() {
    let network = network();
    let songs: Vec<Vec<u8>> = (1..=MAX_FINISHED as u8 + 1).map(song).collect();
    let art = song(200);
    let mut files: Vec<&[u8]> = songs.iter().map(Vec::as_slice).collect();
    files.push(&art);
    let laptop = server(&network.add_node("laptop"), &files, MEMBERS);
    let mut phone = setup(&network, vec![("laptop", &laptop)]);
    // A permit for each file, and none for the one asked again.
    phone.gate = Some(Arc::new(Semaphore::new(files.len())));
    let phone = phone.start(tempfile::tempdir().unwrap());

    for song in &songs {
        phone.request(vec![wanted(song)]).await;
        idle(&phone.downloads).await;
    }
    phone.request(vec![cover(&art)]).await;
    let state = until(&phone.downloads, DownloadState::is_queue_empty).await;
    let mut latest: Vec<BlobId> = songs[1..].iter().map(|song| blob_of(song)).collect();
    assert_eq!(state.finished, latest, "audio only, the oldest dropped");

    let again = latest.remove(0);
    phone.store.rows.lock().unwrap().remove(&again);
    phone.request(vec![wanted(&songs[1])]).await;
    assert_eq!(phone.downloads.state().borrow().finished, latest);
}

#[tokio::test]
async fn covers_download_silently_without_indicators_or_failures() {
    let network = network();
    let (track, art_ok, art_fail) = (song(1), song(2), song(3));
    let laptop = server(&network.add_node("laptop"), &[&track, &art_ok], MEMBERS);
    let mut phone = setup(&network, vec![("laptop", &laptop)]);
    let gate = Arc::new(Semaphore::new(0));
    phone.gate = Some(gate.clone());
    let phone = phone.start(tempfile::tempdir().unwrap());

    let before = phone.downloads.state().borrow().generation;
    assert_eq!(
        phone.request(vec![cover(&art_ok), cover(&art_fail)]).await,
        0
    );
    eventually("cover job never submitted", || {
        phone.downloader.submitted.lock().unwrap().len() == 1
    })
    .await;
    // Running cover and failed cover leave the visible download state completely idle,
    // while queue occupancy still blocks background auto-downloads until the cover finishes.
    // The cover nobody has fails and leaves the count.
    let state = until(&phone.downloads, |state| state.covers_remaining == 1).await;
    assert!(state.is_idle());
    assert_eq!(state.covers_done, 0);
    assert!(!state.is_queue_empty());
    assert!(!state.can_start_background());
    assert!(
        !phone
            .downloads
            .request_if_idle(vec![wanted(&track)], phone.members.clone())
            .await
    );
    assert_eq!(
        (
            state.remaining,
            state.remaining_bytes,
            state.done,
            state.done_bytes
        ),
        (0, 0, 0, 0)
    );
    assert!(state.running.is_empty());
    assert!(state.failures.is_empty());
    assert!(phone.downloader.submitted.lock().unwrap()[0].silent);

    // Finishing the cover bumps generation (so the UI reloads artwork) while staying idle.
    gate.add_permits(1);
    until(&phone.downloads, |state| state.generation > before).await;
    eventually("cover never marked present", || {
        phone.store.row(blob_of(&art_ok)) == Some(Row::Present)
    })
    .await;
    let state = until(&phone.downloads, |state| state.covers_remaining == 0).await;
    assert!(state.is_idle());
    assert!(state.is_queue_empty());
    assert!(state.can_start_background());
    assert_eq!((state.done, state.done_bytes), (0, 0));
    // Only the cover that arrived counts as done.
    assert_eq!(state.covers_done, 1);
    assert!(state.failures.is_empty());

    // Mixed batch: only the audio file appears in counts and gets a non-silent job.
    let art_two = song(4);
    let laptop2 = server(&network.add_node("tablet"), &[&track, &art_two], MEMBERS);
    let mut phone2 = setup(&network, vec![("tablet", &laptop2)]);
    let gate2 = Arc::new(Semaphore::new(0));
    phone2.gate = Some(gate2.clone());
    let phone2 = phone2.start(tempfile::tempdir().unwrap());
    assert_eq!(
        phone2.request(vec![wanted(&track), cover(&art_two)]).await,
        1
    );
    eventually("both jobs never submitted", || {
        phone2.downloader.submitted.lock().unwrap().len() == 2
    })
    .await;
    let state = phone2.downloads.state().borrow().clone();
    assert_eq!(state.remaining, 1);
    assert_eq!(state.remaining_bytes, track.len() as u64);
    assert_eq!(state.covers_remaining, 1);
    assert_eq!(state.running.len(), 1);
    assert!(state.running.contains_key(&blob_of(&track)));
    let submitted = phone2.downloader.submitted.lock().unwrap().clone();
    assert!(
        !submitted
            .iter()
            .find(|j| j.id == blob_of(&track))
            .unwrap()
            .silent
    );
    assert!(
        submitted
            .iter()
            .find(|j| j.id == blob_of(&art_two))
            .unwrap()
            .silent
    );
    gate2.add_permits(2);
    let state = idle(&phone2.downloads).await;
    assert_eq!((state.done, state.done_bytes), (1, track.len() as u64));
    eventually("mixed cover never finished", || {
        phone2.store.row(blob_of(&art_two)) == Some(Row::Present)
    })
    .await;
}

#[tokio::test]
async fn active_cover_leftover_at_start_stays_silent() {
    let network = network();
    let dir = tempfile::tempdir().unwrap();
    let art = song(9);
    let path = dir.path().join("artwork").join("cover.jpg");
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(&path, b"part").unwrap();
    let mut phone = setup(&network, vec![]);
    phone.rows = vec![(
        blob_of(&art),
        Row::Downloading,
        path.clone(),
        art.len() as u64,
    )];
    phone.active = vec![(blob_of(&art), path.clone())];
    let phone = phone.start(dir);
    tokio::time::sleep(Duration::from_millis(100)).await;
    let state = phone.downloads.state().borrow().clone();
    assert!(state.is_idle());
    assert!(state.running.is_empty());
    assert_eq!(state.remaining_bytes, 0);
}

#[tokio::test]
async fn cover_no_space_does_not_pause_unrelated_audio() {
    let network = network();
    let (track, art) = (song(11), song(12));
    let laptop = server(&network.add_node("laptop"), &[&track, &art], MEMBERS);
    let mut phone = setup(&network, vec![("laptop", &laptop)]);
    let gate = Arc::new(Semaphore::new(0));
    phone.gate = Some(gate.clone());
    let phone = phone.start(tempfile::tempdir().unwrap());
    phone
        .downloader
        .failures
        .lock()
        .unwrap()
        .insert(blob_of(&art), Failure::NoSpace);

    assert_eq!(phone.request(vec![wanted(&track), cover(&art)]).await, 1);
    // Cover fails immediately with NoSpace; audio stays running and unpaused.
    eventually("cover failure never settled", || {
        phone.downloads.state().borrow().covers_remaining == 0
    })
    .await;
    let state = phone.downloads.state().borrow().clone();
    assert_eq!(state.paused, None);
    assert_eq!(state.remaining, 1);
    assert!(state.running.contains_key(&blob_of(&track)));
    assert!(state.failures.is_empty());

    // Releasing the gate lets the audio download finish normally.
    gate.add_permits(1);
    let state = idle(&phone.downloads).await;
    assert_eq!(state.paused, None);
    assert_eq!(state.done, 1);
    assert!(state.failures.is_empty());
    assert_eq!(phone.store.row(blob_of(&track)), Some(Row::Present));
}

#[tokio::test]
async fn request_at_start_for_invalid_leftover_is_not_dropped() {
    // An inactive leftover row with corrupt bytes on disk must be settled
    // before admitting requests; otherwise `absent` skips the blob as
    // `Downloading` and verification then abandons it, losing the request.
    let network = network();
    let track = song(13);
    let laptop = server(&network.add_node("laptop"), &[&track], MEMBERS);
    let dir = tempfile::tempdir().unwrap();
    let corrupt_path = dir.path().join("corrupt-leftover.flac");
    std::fs::write(&corrupt_path, b"corrupt partial bytes").unwrap();

    let mut phone = setup(&network, vec![("laptop", &laptop)]);
    phone.rows = vec![(
        blob_of(&track),
        Row::Downloading,
        corrupt_path.clone(),
        track.len() as u64,
    )];
    let phone = phone.start(dir);

    // Send the request immediately after startup without waiting.
    let queued = phone.request(vec![wanted(&track)]).await;
    assert_eq!(queued, 1, "request for invalid leftover must be admitted");
    let state = idle(&phone.downloads).await;
    assert_eq!(state.done, 1);
    assert!(state.failures.is_empty());
    assert_eq!(phone.store.row(blob_of(&track)), Some(Row::Present));
}
