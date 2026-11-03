//! The download queue against fake devices and a store in a temporary
//! folder: which device is asked, resuming, checking, the batch's state.

use std::collections::{HashMap, HashSet};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use tape_core::ops::BlobId;
use tape_network::PeerId;
use tape_transfer::{
    DownloadState, Downloads, FetchError, Fetched, Fetcher, FileKind, Sources, Store,
    TransferFuture, Wanted,
};

/// How a fake device behaves.
#[derive(Clone, Default)]
struct Peer {
    files: HashMap<BlobId, Vec<u8>>,
    unreachable: bool,
    /// Sends this many bytes, then fails (the connection dropped).
    cut_after: Option<usize>,
    /// Sends other bytes than the file's.
    corrupt: bool,
    /// Waits for a permit before sending (a download in flight).
    gate: Option<Arc<tokio::sync::Semaphore>>,
}

#[derive(Default)]
struct FakeNetwork {
    peers: Mutex<HashMap<PeerId, Peer>>,
    /// (peer, blob, offset) of every fetch.
    calls: Mutex<Vec<(PeerId, BlobId, u64)>>,
}

impl Fetcher for FakeNetwork {
    fn fetch<'a>(
        &'a self,
        peer: &'a PeerId,
        blob: BlobId,
        partial: &'a Path,
    ) -> TransferFuture<'a, Result<Fetched, FetchError>> {
        Box::pin(async move {
            let offset = std::fs::metadata(partial).map(|m| m.len()).unwrap_or(0);
            self.calls
                .lock()
                .unwrap()
                .push((peer.clone(), blob, offset));
            let behaviour = self.peers.lock().unwrap().get(peer).cloned().unwrap();
            if let Some(gate) = &behaviour.gate {
                gate.acquire().await.unwrap().forget();
            }
            if behaviour.unreachable {
                return Err(FetchError::Unreachable);
            }
            let Some(mut bytes) = behaviour.files.get(&blob).cloned() else {
                return Err(FetchError::NotThere);
            };
            if behaviour.corrupt {
                bytes
                    .iter_mut()
                    .for_each(|byte| *byte = byte.wrapping_add(1));
            }
            let rest = &bytes[offset as usize..];
            let mut file = std::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(partial)
                .unwrap();
            if let Some(cut) = behaviour.cut_after {
                file.write_all(&rest[..cut.min(rest.len())]).unwrap();
                return Err(FetchError::Failed("connection dropped".into()));
            }
            file.write_all(rest).unwrap();
            // Let other downloads run, as a real network would.
            tokio::task::yield_now().await;
            Ok(Fetched {
                extension: Some("flac".into()),
            })
        })
    }
}

/// Files stored in a folder, by blob id.
struct FolderStore {
    dir: PathBuf,
    stored: Mutex<HashSet<BlobId>>,
}

impl Store for FolderStore {
    fn has<'a>(&'a self, wanted: &'a Wanted) -> TransferFuture<'a, bool> {
        Box::pin(async move { self.stored.lock().unwrap().contains(&wanted.blob) })
    }

    fn partial_path(&self, wanted: &Wanted) -> PathBuf {
        self.dir.join(format!("{}.part", wanted.blob))
    }

    fn store<'a>(
        &'a self,
        wanted: &'a Wanted,
        partial: PathBuf,
        extension: Option<String>,
    ) -> TransferFuture<'a, Result<(), String>> {
        Box::pin(async move {
            let name = format!("{}.{}", wanted.blob, extension.unwrap_or_default());
            std::fs::rename(partial, self.dir.join(name)).map_err(|e| e.to_string())?;
            self.stored.lock().unwrap().insert(wanted.blob);
            Ok(())
        })
    }
}

struct Fixed(Vec<PeerId>);

impl Sources for Fixed {
    fn peers(&self) -> Vec<PeerId> {
        self.0.clone()
    }
}

fn song(n: u8) -> (Wanted, Vec<u8>) {
    let bytes: Vec<u8> = (0..10_000u32).map(|i| (i as u8) ^ n).collect();
    let wanted = Wanted {
        blob: BlobId(*blake3::hash(&bytes).as_bytes()),
        kind: FileKind::Audio,
        size: bytes.len() as u64,
    };
    (wanted, bytes)
}

fn peer(name: &str) -> PeerId {
    PeerId::from(name)
}

struct Fixture {
    network: Arc<FakeNetwork>,
    store: Arc<FolderStore>,
    downloads: Downloads,
    _dir: tempfile::TempDir,
}

fn fixture(peers: Vec<(&str, Peer)>) -> Fixture {
    let dir = tempfile::tempdir().unwrap();
    let network = Arc::new(FakeNetwork::default());
    let order = peers.iter().map(|(name, _)| peer(name)).collect();
    *network.peers.lock().unwrap() = peers
        .into_iter()
        .map(|(name, behaviour)| (peer(name), behaviour))
        .collect();
    let store = Arc::new(FolderStore {
        dir: dir.path().to_path_buf(),
        stored: Mutex::new(HashSet::new()),
    });
    let downloads = Downloads::start(network.clone(), store.clone(), Arc::new(Fixed(order)), 3);
    Fixture {
        network,
        store,
        downloads,
        _dir: dir,
    }
}

impl Fixture {
    async fn finished(&self) -> DownloadState {
        let mut state = self.downloads.state();
        tokio::time::timeout(
            Duration::from_secs(5),
            state.wait_for(DownloadState::is_idle),
        )
        .await
        .expect("the batch finishes")
        .unwrap()
        .clone()
    }

    fn stored(&self, wanted: &Wanted) -> Option<Vec<u8>> {
        std::fs::read(self.store.dir.join(format!("{}.flac", wanted.blob))).ok()
    }

    fn calls(&self) -> Vec<(PeerId, BlobId, u64)> {
        self.network.calls.lock().unwrap().clone()
    }
}

fn with(files: &[(Wanted, Vec<u8>)]) -> Peer {
    Peer {
        files: files
            .iter()
            .map(|(wanted, bytes)| (wanted.blob, bytes.clone()))
            .collect(),
        ..Peer::default()
    }
}

#[tokio::test]
async fn a_batch_is_downloaded_and_counted() {
    let songs: Vec<_> = (0..8).map(song).collect();
    let f = fixture(vec![("laptop", with(&songs))]);
    let queued = f.downloads.request(songs.iter().map(|(wanted, _)| *wanted));
    assert_eq!(queued, 8);
    let state = f.finished().await;
    assert_eq!((state.done, state.failed), (8, 0));
    assert_eq!(state.bytes_done, 80_000);
    assert_eq!(state.bytes_total, 80_000);
    for (wanted, bytes) in &songs {
        assert_eq!(f.stored(wanted).as_ref(), Some(bytes));
    }
}

#[tokio::test]
async fn files_already_here_or_already_queued_are_not_downloaded_again() {
    let songs: Vec<_> = (0..3).map(song).collect();
    let f = fixture(vec![("laptop", with(&songs))]);
    f.store.stored.lock().unwrap().insert(songs[0].0.blob);
    let wanted: Vec<Wanted> = songs.iter().map(|(wanted, _)| *wanted).collect();
    let queued = f
        .downloads
        .request(wanted.iter().copied().chain(wanted.clone()));
    assert_eq!(queued, 3);
    let state = f.finished().await;
    assert_eq!(state.done, 3);
    let fetched: Vec<BlobId> = f.calls().into_iter().map(|(_, blob, _)| blob).collect();
    assert_eq!(fetched.len(), 2);
    assert!(!fetched.contains(&songs[0].0.blob));
}

#[tokio::test]
async fn devices_are_asked_in_turn_until_one_has_the_file() {
    let (wanted, bytes) = song(1);
    let f = fixture(vec![
        (
            "asleep",
            Peer {
                unreachable: true,
                ..Peer::default()
            },
        ),
        ("phone", Peer::default()),
        ("laptop", with(&[(wanted, bytes.clone())])),
    ]);
    f.downloads.request([wanted]);
    assert_eq!(f.finished().await.done, 1);
    let asked: Vec<PeerId> = f.calls().into_iter().map(|(peer, _, _)| peer).collect();
    assert_eq!(asked, [peer("asleep"), peer("phone"), peer("laptop")]);
    assert_eq!(f.stored(&wanted), Some(bytes));
}

#[tokio::test]
async fn a_wrong_file_is_never_kept() {
    let (wanted, bytes) = song(1);
    let f = fixture(vec![
        (
            "liar",
            Peer {
                corrupt: true,
                ..with(&[(wanted, bytes.clone())])
            },
        ),
        ("laptop", with(&[(wanted, bytes.clone())])),
    ]);
    f.downloads.request([wanted]);
    assert_eq!(f.finished().await.done, 1);
    // The laptop started over: nothing from the liar was kept.
    assert_eq!(f.calls()[1], (peer("laptop"), wanted.blob, 0));
    assert_eq!(f.stored(&wanted), Some(bytes));

    // Alone, the liar's file fails the download.
    let (other, other_bytes) = song(2);
    let f = fixture(vec![(
        "liar",
        Peer {
            corrupt: true,
            ..with(&[(other, other_bytes)])
        },
    )]);
    f.downloads.request([other]);
    let state = f.finished().await;
    assert_eq!(state.failed, 1);
    assert!(state.failures[0].reason.contains("hash"), "{state:?}");
    assert_eq!(f.stored(&other), None);
    assert!(!f.store.partial_path(&other).exists());
}

#[tokio::test]
async fn a_cut_download_resumes_from_where_it_stopped() {
    let (wanted, bytes) = song(1);
    let f = fixture(vec![
        (
            "flaky",
            Peer {
                cut_after: Some(4_000),
                ..with(&[(wanted, bytes.clone())])
            },
        ),
        ("laptop", with(&[(wanted, bytes.clone())])),
    ]);
    f.downloads.request([wanted]);
    assert_eq!(f.finished().await.done, 1);
    assert_eq!(
        f.calls(),
        [
            (peer("flaky"), wanted.blob, 0),
            (peer("laptop"), wanted.blob, 4_000)
        ]
    );
    assert_eq!(f.stored(&wanted), Some(bytes));
}

#[tokio::test]
async fn failures_say_why_and_a_new_batch_starts_afresh() {
    let (missing, _) = song(1);
    let f = fixture(vec![
        ("phone", Peer::default()),
        (
            "asleep",
            Peer {
                unreachable: true,
                ..Peer::default()
            },
        ),
    ]);
    f.downloads.request([missing]);
    let state = f.finished().await;
    assert_eq!(state.failed, 1);
    assert_eq!(
        state.failures[0].reason,
        "no device that has it is reachable"
    );

    // The next request is a new batch.
    let (here, bytes) = song(2);
    f.network
        .peers
        .lock()
        .unwrap()
        .insert(peer("phone"), with(&[(here, bytes)]));
    f.downloads.request([here]);
    let state = f.finished().await;
    assert_eq!((state.done, state.failed), (1, 0));
    assert!(state.failures.is_empty());
    assert_eq!(state.bytes_total, 10_000);
}

#[tokio::test]
async fn without_other_devices_nothing_can_be_downloaded() {
    let (wanted, _) = song(1);
    let f = fixture(vec![]);
    f.downloads.request([wanted]);
    let state = f.finished().await;
    assert_eq!(state.failures[0].reason, "no other device to download from");
}

#[tokio::test(flavor = "current_thread")]
async fn cancelling_drops_what_is_still_waiting() {
    let songs: Vec<_> = (0..10).map(song).collect();
    let f = fixture(vec![("laptop", with(&songs))]);
    // Nothing runs before the test yields: all ten are waiting.
    f.downloads.request(songs.iter().map(|(wanted, _)| *wanted));
    f.downloads.cancel();
    let state = f.finished().await;
    assert_eq!(state.waiting, 0);
    assert_eq!(state.done + state.failed, 0);
    assert_eq!(state.bytes_total, 0);
    assert!(f.calls().is_empty());
    // Cancelled files can be requested again.
    assert_eq!(f.downloads.request([songs[0].0]), 1);
    assert_eq!(f.finished().await.done, 1);
}

#[tokio::test]
async fn bad_bytes_inherited_from_another_device_do_not_condemn_a_good_one() {
    let (wanted, bytes) = song(1);
    let f = fixture(vec![
        (
            // Sends 4,000 wrong bytes, then drops the connection.
            "liar",
            Peer {
                corrupt: true,
                cut_after: Some(4_000),
                ..with(&[(wanted, bytes.clone())])
            },
        ),
        ("laptop", with(&[(wanted, bytes.clone())])),
    ]);
    f.downloads.request([wanted]);
    let state = f.finished().await;
    assert_eq!((state.done, state.failed), (1, 0), "{state:?}");
    // The laptop resumed, the result was wrong, it was asked again from
    // the start.
    assert_eq!(
        f.calls(),
        [
            (peer("liar"), wanted.blob, 0),
            (peer("laptop"), wanted.blob, 4_000),
            (peer("laptop"), wanted.blob, 0)
        ]
    );
    assert_eq!(f.stored(&wanted), Some(bytes));
}

#[tokio::test]
async fn a_wrong_partial_file_left_from_before_is_recovered_from() {
    let (wanted, bytes) = song(1);
    let f = fixture(vec![("laptop", with(&[(wanted, bytes.clone())]))]);
    std::fs::write(f.store.partial_path(&wanted), vec![0xff; 3_000]).unwrap();
    f.downloads.request([wanted]);
    assert_eq!(f.finished().await.done, 1);
    assert_eq!(f.stored(&wanted), Some(bytes));
}

#[tokio::test]
async fn each_batch_has_its_own_number() {
    let (first, first_bytes) = song(1);
    let (second, second_bytes) = song(2);
    let f = fixture(vec![(
        "laptop",
        with(&[(first, first_bytes), (second, second_bytes)]),
    )]);
    f.downloads.request([first]);
    let one = f.finished().await;
    f.downloads.request([second]);
    let two = f.finished().await;
    // Same counts, different batches: an observer can tell they are two.
    assert_eq!((one.done, two.done), (1, 1));
    assert_eq!(two.batch, one.batch + 1);
}

#[tokio::test]
async fn cancelling_lets_running_downloads_finish_and_drops_the_rest() {
    let songs: Vec<_> = (0..5).map(song).collect();
    let gate = Arc::new(tokio::sync::Semaphore::new(0));
    let f = fixture(vec![(
        "laptop",
        Peer {
            gate: Some(gate.clone()),
            ..with(&songs)
        },
    )]);
    f.downloads.request(songs.iter().map(|(wanted, _)| *wanted));
    // Three workers: three running, two waiting.
    let mut state = f.downloads.state();
    tokio::time::timeout(
        Duration::from_secs(5),
        state.wait_for(|state| state.running == 3),
    )
    .await
    .unwrap()
    .unwrap();
    // ...and all three in the hands of the device.
    while f.calls().len() < 3 {
        tokio::time::sleep(Duration::from_millis(1)).await;
    }
    f.downloads.cancel();
    assert_eq!(f.downloads.state().borrow().waiting, 0);
    // A running file requested again is not queued twice.
    let running: Vec<BlobId> = f.calls().into_iter().map(|(_, blob, _)| blob).collect();
    assert_eq!(
        f.downloads
            .request([songs.iter().find(|(w, _)| w.blob == running[0]).unwrap().0]),
        0
    );

    gate.add_permits(10);
    let state = f.finished().await;
    assert_eq!((state.done, state.failed), (3, 0));
    assert_eq!(f.calls().len(), 3);
    for (wanted, bytes) in &songs {
        let expected = running.contains(&wanted.blob).then(|| bytes.clone());
        assert_eq!(f.stored(wanted), expected);
    }
}
