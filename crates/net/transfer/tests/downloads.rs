//! Downloads against devices on the simulated network, with real ticket
//! desks, a fake downloader (it copies the file the ticket gives) and an
//! in-memory storage. ADR 0005, sections 4 and 5.

use std::collections::{HashMap, HashSet};
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use tape_core::ops::BlobId;
use tape_downloader::{Downloader, Event, EventSender, Job};
use tape_network::PeerId;
use tape_network::sim::{SimConfig, SimNetwork, SimNode};
use tape_transfer::tickets::{self, Request, Response, TicketDesk};
use tape_transfer::{
    DownloadState, Downloads, FileKind, InProgress, Shelf, Sources, Store, TransferFuture, Wanted,
};
use tokio::sync::{Semaphore, mpsc};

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

/// A member with these files (`corrupt`: it sends wrong bytes).
fn server(node: &SimNode, files: &[&[u8]], members: &[&str]) -> Server {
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
        library: LIBRARY.to_owned(),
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
/// bytes are flipped.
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
            tokio::spawn(async move {
                if let Some(gate) = gate {
                    gate.acquire().await.unwrap().forget();
                }
                let source = match desk {
                    Some(desk) => desk.redeem(&token, blob).await,
                    None => None,
                };
                let result = match source {
                    Some(source) => {
                        let mut bytes = std::fs::read(source).unwrap();
                        if corrupt {
                            bytes[0] ^= 1;
                        }
                        std::fs::create_dir_all(job.destination.parent().unwrap()).unwrap();
                        std::fs::write(&job.destination, bytes).unwrap();
                        Ok(())
                    }
                    None => Err("no such file".to_owned()),
                };
                // Cancelled meanwhile: the event was sent by `cancel`.
                if active.lock().unwrap().remove(&job.id).is_none() {
                    return;
                }
                let event = match result {
                    Ok(()) => Event::Finished(job.id),
                    Err(reason) => {
                        let _ = std::fs::remove_file(&job.destination);
                        Event::Failed { id: job.id, reason }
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
                        reason: "cancelled".to_owned(),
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
        self.dir.join("audio").join(name)
    }

    fn begin<'a>(
        &'a self,
        wanted: &'a Wanted,
        path: &'a Path,
    ) -> TransferFuture<'a, Result<bool, String>> {
        let mut rows = self.rows.lock().unwrap();
        let claimed = !rows.contains_key(&wanted.blob);
        if claimed {
            rows.insert(
                wanted.blob,
                (Row::Downloading, path.to_owned(), wanted.size),
            );
        }
        Box::pin(async move { Ok(claimed) })
    }

    fn finish<'a>(
        &'a self,
        blob: BlobId,
        path: &'a Path,
    ) -> TransferFuture<'a, Result<(), String>> {
        let mut rows = self.rows.lock().unwrap();
        if let Some((row, at, _)) = rows.get_mut(&blob)
            && *row == Row::Downloading
            && at == path
        {
            *row = Row::Present;
        }
        Box::pin(async { Ok(()) })
    }

    fn abandon(&self, blob: BlobId) -> TransferFuture<'_, ()> {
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

    fn in_progress(&self) -> TransferFuture<'_, Vec<InProgress>> {
        let rows = self
            .rows
            .lock()
            .unwrap()
            .iter()
            .filter(|(_, (row, _, _))| *row == Row::Downloading)
            .map(|(blob, (_, path, size))| InProgress {
                blob: *blob,
                path: path.clone(),
                size: *size,
            })
            .collect();
        Box::pin(async move { rows })
    }
}

struct Members {
    peers: Vec<PeerId>,
    addresses: HashMap<PeerId, SocketAddr>,
}

impl Sources for Members {
    fn library(&self) -> String {
        LIBRARY.to_owned()
    }

    fn peers(&self) -> Vec<PeerId> {
        self.peers.clone()
    }

    fn address(&self, peer: &PeerId) -> Option<SocketAddr> {
        self.addresses.get(peer).copied()
    }
}

/// The phone, downloading from members on `network`.
struct Phone {
    downloads: Downloads,
    store: Arc<MemoryStore>,
    downloader: Arc<FakeDownloader>,
    _dir: tempfile::TempDir,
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
        });
        let store = Arc::new(MemoryStore {
            dir: dir.path().to_owned(),
            rows: Mutex::new(
                self.rows
                    .into_iter()
                    .map(|(blob, row, path, size)| (blob, (row, path, size)))
                    .collect(),
            ),
        });
        let downloads = Downloads::start(
            Arc::new(node),
            downloader.clone(),
            events,
            store.clone(),
            Arc::new(Members { peers, addresses }),
        );
        Phone {
            downloads,
            store,
            downloader,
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
    }
}

async fn idle(downloads: &Downloads) -> DownloadState {
    let mut state = downloads.state();
    tokio::time::timeout(Duration::from_secs(10), async {
        state
            .wait_for(|state| state.batch > 0 && state.is_idle())
            .await
            .unwrap()
            .clone()
    })
    .await
    .expect("the batch never ended")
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
        .downloads
        .request(songs.iter().map(|s| wanted(s)).collect())
        .await;
    assert_eq!(queued, 3);
    let state = idle(&phone.downloads).await;
    assert_eq!((state.batch, state.done, state.failed), (1, 3, 0));
    assert_eq!(state.bytes_done, state.bytes_total);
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
    assert_eq!(phone.downloads.request(all()).await, 1);
    // Asked again while it downloads: nothing more.
    assert_eq!(phone.downloads.request(all()).await, 0);
    gate.add_permits(10);
    let state = idle(&phone.downloads).await;
    assert_eq!((state.done, state.failed), (1, 0));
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
        .downloads
        .request(vec![wanted(&one), wanted(&two), wanted(&three)])
        .await;
    let state = idle(&phone.downloads).await;
    assert_eq!((state.done, state.failed), (3, 0), "{:?}", state.failures);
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

    phone
        .downloads
        .request(vec![wanted(&one), wanted(&two)])
        .await;
    let state = idle(&phone.downloads).await;
    // The tablet had the right one; nobody had a right copy of the other.
    assert_eq!((state.done, state.failed), (1, 1));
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
    phone.downloads.request(vec![wanted(&song(1))]).await;
    let state = idle(&phone.downloads).await;
    assert_eq!((state.done, state.failed), (0, 1));
    assert_eq!(state.failures[0].reason, "no device to download from");
}

#[tokio::test]
async fn cancelling_deletes_what_was_started_and_a_new_batch_counts_anew() {
    let network = network();
    let (one, two) = (song(1), song(2));
    let laptop = server(&network.add_node("laptop"), &[&one, &two], MEMBERS);
    let mut phone = setup(&network, vec![("laptop", &laptop)]);
    let gate = Arc::new(Semaphore::new(0));
    phone.gate = Some(gate.clone());
    let phone = phone.start(tempfile::tempdir().unwrap());

    phone
        .downloads
        .request(vec![wanted(&one), wanted(&two)])
        .await;
    let mut state = phone.downloads.state();
    state.wait_for(|state| state.running == 2).await.unwrap();
    phone.downloads.cancel();
    state.wait_for(|state| state.is_idle()).await.unwrap();
    assert_eq!(phone.downloader.active(), Some(vec![]));
    // The rows go once the cancelled jobs have ended.
    let started = std::time::Instant::now();
    while phone.store.row(blob_of(&one)).is_some() || phone.store.row(blob_of(&two)).is_some() {
        assert!(
            started.elapsed() < Duration::from_secs(5),
            "rows never removed"
        );
        tokio::time::sleep(Duration::from_millis(10)).await;
    }

    // Asked again: a new batch, which completes.
    gate.add_permits(10);
    assert_eq!(phone.downloads.request(vec![wanted(&one)]).await, 1);
    let state = idle(&phone.downloads).await;
    assert_eq!((state.batch, state.done, state.failed), (2, 1, 0));
    assert_eq!(phone.store.row(blob_of(&one)), Some(Row::Present));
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
    phone.rows = vec![(blob_of(&cut), Row::Downloading, path.clone(), cut.len() as u64)];
    let phone = phone.start(dir);
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert_eq!(phone.store.row(blob_of(&cut)), Some(Row::Downloading));
    assert_eq!(phone.store.in_progress().await.len(), 1);
    assert!(path.exists());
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
    let mut state = phone.downloads.state();
    state.wait_for(|state| state.running == 1).await.unwrap();
    phone.downloads.cancel();
    state.wait_for(|state| state.is_idle()).await.unwrap();
    let started = std::time::Instant::now();
    while phone.store.row(blob_of(&running)).is_some() {
        assert!(started.elapsed() < Duration::from_secs(5), "never removed");
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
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
        phone.downloads.request(vec![wanted(&one)]).await;
        phone.downloads.state().borrow().clone()
    };
    assert_eq!(state.batch, 0, "a file here is not even queued");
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

    phone.downloads.request(vec![wanted(&one)]).await;
    phone.downloads.cancel();
    phone.downloads.request(vec![wanted(&one)]).await;
    let mut state = phone.downloads.state();
    let state = tokio::time::timeout(Duration::from_secs(10), async {
        state
            .wait_for(|state| state.batch == 2 && state.is_idle())
            .await
            .unwrap()
            .clone()
    })
    .await
    .expect("the second batch never ended");
    assert_eq!((state.done, state.failed), (1, 0), "{:?}", state.failures);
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

    phone.downloads.request(vec![wanted(&one)]).await;
    let mut state = phone.downloads.state();
    state.wait_for(|state| state.running == 1).await.unwrap();
    phone.downloads.cancel();
    // Asked again before the cancelled job has ended: kept, not dropped.
    gate.add_permits(10);
    assert_eq!(phone.downloads.request(vec![wanted(&one)]).await, 1);
    let state = tokio::time::timeout(Duration::from_secs(10), async {
        state
            .wait_for(|state| state.batch == 2 && state.is_idle())
            .await
            .unwrap()
            .clone()
    })
    .await
    .expect("never downloaded");
    assert_eq!((state.done, state.failed), (1, 0), "{:?}", state.failures);
    assert_eq!(phone.store.row(blob_of(&one)), Some(Row::Present));
    assert_eq!(phone.downloader.submitted.lock().unwrap().len(), 2);
}
