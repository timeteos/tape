//! `Sources::member_failed`: told when a member fails us (no answer, a
//! transfer cut short), not when it merely does not have a file. Small
//! fakes over real ticket desks on the simulated network.

use std::collections::{HashMap, HashSet};
use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use tape_core::ops::BlobId;
use tape_downloader::{Downloader, Event, EventSender, Failure, Job};
use tape_network::PeerId;
use tape_network::sim::{SimConfig, SimNetwork, SimNode};
use tape_transfer::tickets::TicketDesk;
use tape_transfer::{
    DownloadState, Downloads, FileKind, InProgress, Shelf, Sources, Store, TransferFuture, Wanted,
};
use tokio::sync::mpsc;

const LIBRARY: &str = "music";

fn song() -> Vec<u8> {
    (0..20_000u32).map(|i| i as u8).collect()
}

fn blob_of(bytes: &[u8]) -> BlobId {
    BlobId(*blake3::hash(bytes).as_bytes())
}

fn address(n: usize) -> SocketAddr {
    SocketAddr::from(([10, 0, 0, n as u8 + 1], 47474))
}

struct FolderShelf {
    files: HashMap<BlobId, PathBuf>,
}

impl Shelf for FolderShelf {
    fn library(&self) -> String {
        LIBRARY.to_owned()
    }

    fn offer(&self, blobs: Vec<BlobId>) -> TransferFuture<'_, Vec<(BlobId, Option<String>)>> {
        let offered = blobs
            .into_iter()
            .filter(|blob| self.files.contains_key(blob))
            .map(|blob| (blob, Some("flac".to_owned())))
            .collect();
        Box::pin(async move { offered })
    }

    fn locate(&self, blob: BlobId) -> TransferFuture<'_, Option<PathBuf>> {
        let path = self.files.get(&blob).cloned();
        Box::pin(async move { path })
    }

    fn is_member(&self, _peer: &PeerId) -> bool {
        true
    }
}

/// A member with these files.
struct Server {
    desk: Arc<TicketDesk>,
    _dir: tempfile::TempDir,
}

fn server(node: &SimNode, files: &[&[u8]]) -> Server {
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
    let desk = TicketDesk::new(Arc::new(FolderShelf { files }));
    desk.start_server(node);
    Server { desk, _dir: dir }
}

/// Copies what the ticket gives; from the addresses in `cut`, the transfer
/// fails instead.
struct FakeDownloader {
    desks: HashMap<SocketAddr, Arc<TicketDesk>>,
    events: EventSender,
    cut: HashSet<SocketAddr>,
}

impl Downloader for FakeDownloader {
    fn submit(&self, jobs: Vec<Job>) {
        for job in jobs {
            let rest = job.url.strip_prefix("https://").unwrap();
            let (address, path) = rest.split_once('/').unwrap();
            let (token, blob) = path.strip_prefix("t/").unwrap().split_once('/').unwrap();
            let address: SocketAddr = address.parse().unwrap();
            let blob = BlobId::parse_text(&format!("blake3:{blob}")).unwrap();
            let token = token.to_owned();
            let desk = self.desks.get(&address).cloned();
            let cut = self.cut.contains(&address);
            let events = self.events.clone();
            tokio::spawn(async move {
                let source = match desk {
                    Some(desk) if !cut => desk.redeem(&token, blob).await,
                    _ => None,
                };
                let event = match source {
                    Some(source) => {
                        std::fs::create_dir_all(job.destination.parent().unwrap()).unwrap();
                        std::fs::copy(source, &job.destination).unwrap();
                        Event::Finished(job.id)
                    }
                    None => Event::Failed {
                        id: job.id,
                        failure: Failure::Peer("cut short".to_owned()),
                    },
                };
                let _ = events.send(event);
            });
        }
    }

    fn cancel(&self, _ids: &[BlobId]) {}

    fn active(&self) -> Option<Vec<BlobId>> {
        Some(Vec::new())
    }
}

/// Rows in memory, over a real folder.
struct MemoryStore {
    dir: PathBuf,
    rows: Mutex<HashMap<BlobId, PathBuf>>,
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
        self.dir
            .join(format!("{}.{}", wanted.blob, extension.unwrap_or("bin")))
    }

    fn begin_many<'a>(
        &'a self,
        destinations: &'a [(Wanted, PathBuf)],
    ) -> TransferFuture<'a, Result<Vec<bool>, String>> {
        let mut rows = self.rows.lock().unwrap();
        let claimed = destinations
            .iter()
            .map(|(wanted, path)| rows.insert(wanted.blob, path.clone()).is_none())
            .collect();
        Box::pin(async move { Ok(claimed) })
    }

    fn finish_many<'a>(
        &'a self,
        _files: &'a [InProgress],
    ) -> TransferFuture<'a, Result<(), String>> {
        Box::pin(async { Ok(()) })
    }

    fn abandon(&self, blob: BlobId, _kind: FileKind) -> TransferFuture<'_, ()> {
        self.rows.lock().unwrap().remove(&blob);
        Box::pin(async {})
    }

    fn in_progress(&self) -> TransferFuture<'_, Vec<InProgress>> {
        Box::pin(async { Vec::new() })
    }

    fn downloading(&self, _blob: BlobId) -> TransferFuture<'_, Option<InProgress>> {
        Box::pin(async { None })
    }
}

/// The members to ask, in order; records whom it was told failed.
struct Members {
    peers: Vec<PeerId>,
    failed: Arc<Mutex<Vec<PeerId>>>,
}

impl Sources for Members {
    fn library(&self) -> String {
        LIBRARY.to_owned()
    }

    fn peers(&self) -> Vec<PeerId> {
        self.peers.clone()
    }

    fn address(&self, peer: &PeerId) -> Option<SocketAddr> {
        let at = self.peers.iter().position(|p| p == peer)?;
        Some(address(at))
    }

    fn member_failed(&self, peer: &PeerId) {
        self.failed.lock().unwrap().push(peer.clone());
    }
}

struct Phone {
    downloads: Downloads,
    members: Arc<Members>,
    failed: Arc<Mutex<Vec<PeerId>>>,
    _dir: tempfile::TempDir,
}

/// The phone, downloading from `members` in this order; the transfers from
/// `cut` fail.
fn phone(network: &SimNetwork, members: &[(&str, &Server)], cut: &[&str]) -> Phone {
    let node = network.add_node("phone");
    let peers: Vec<PeerId> = members
        .iter()
        .map(|(name, _)| PeerId::from(*name))
        .collect();
    let desks = members
        .iter()
        .enumerate()
        .map(|(i, (_, server))| (address(i), Arc::clone(&server.desk)))
        .collect();
    let cut = members
        .iter()
        .enumerate()
        .filter(|(_, (name, _))| cut.contains(name))
        .map(|(i, _)| address(i))
        .collect();
    let (sender, events) = mpsc::unbounded_channel();
    let dir = tempfile::tempdir().unwrap();
    let failed = Arc::new(Mutex::new(Vec::new()));
    let downloads = Downloads::start(
        Arc::new(node),
        Arc::new(FakeDownloader {
            desks,
            events: sender,
            cut,
        }),
        events,
        Arc::new(MemoryStore {
            dir: dir.path().to_owned(),
            rows: Mutex::default(),
        }),
    );
    Phone {
        downloads,
        members: Arc::new(Members {
            peers,
            failed: Arc::clone(&failed),
        }),
        failed,
        _dir: dir,
    }
}

impl Phone {
    async fn request(&self, files: Vec<Wanted>) -> usize {
        self.downloads.request(files, self.members.clone()).await
    }
}

async fn idle(downloads: &Downloads) -> DownloadState {
    let mut state = downloads.state();
    tokio::time::timeout(Duration::from_secs(10), async {
        state
            .wait_for(|state| state.is_idle())
            .await
            .unwrap()
            .clone()
    })
    .await
    .expect("the batch never ended")
}

fn wanted(bytes: &[u8]) -> Wanted {
    Wanted {
        blob: blob_of(bytes),
        kind: FileKind::Audio,
        size: bytes.len() as u64,
    }
}

fn network() -> SimNetwork {
    SimNetwork::new(7, SimConfig::RELIABLE)
}

#[tokio::test]
async fn an_unreachable_member_is_reported_even_if_the_next_one_serves_the_file() {
    let network = network();
    let song = song();
    let desktop = server(&network.add_node("desktop"), &[&song]);
    let laptop = server(&network.add_node("laptop"), &[&song]);
    network.partition(&PeerId::from("phone"), &PeerId::from("desktop"));
    let phone = phone(&network, &[("desktop", &desktop), ("laptop", &laptop)], &[]);

    phone.request(vec![wanted(&song)]).await;
    let state = idle(&phone.downloads).await;
    assert_eq!(
        (state.done, state.failures.len()),
        (1, 0),
        "{:?}",
        state.failures
    );
    assert_eq!(*phone.failed.lock().unwrap(), [PeerId::from("desktop")]);
}

#[tokio::test]
async fn a_transfer_that_fails_is_reported() {
    let network = network();
    let song = song();
    let laptop = server(&network.add_node("laptop"), &[&song]);
    let tablet = server(&network.add_node("tablet"), &[&song]);
    let phone = phone(
        &network,
        &[("laptop", &laptop), ("tablet", &tablet)],
        &["laptop"],
    );

    phone.request(vec![wanted(&song)]).await;
    let state = idle(&phone.downloads).await;
    assert_eq!(
        (state.done, state.failures.len()),
        (1, 0),
        "{:?}",
        state.failures
    );
    assert_eq!(*phone.failed.lock().unwrap(), [PeerId::from("laptop")]);
}

#[tokio::test]
async fn a_member_without_the_file_is_not_reported() {
    let network = network();
    let song = song();
    let laptop = server(&network.add_node("laptop"), &[]);
    let phone = phone(&network, &[("laptop", &laptop)], &[]);

    phone.request(vec![wanted(&song)]).await;
    let state = idle(&phone.downloads).await;
    assert_eq!((state.done, state.failures.len()), (0, 1));
    assert!(phone.failed.lock().unwrap().is_empty());
}
