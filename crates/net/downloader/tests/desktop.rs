//! The desktop downloader against the real ticket route of `tape-network`,
//! over localhost (ADR 0005, sections 2 and 5).

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use tape_core::ops::BlobId;
use tape_downloader::desktop::DesktopDownloader;
use tape_downloader::{Downloader, Event, Failure, Job};
use tape_network::files::{FilesFuture, Tickets, ticket_path};
use tape_network::identity::Identity;
use tape_network::lan::{LanConfig, LanNetwork, MemoryPeers};
use tokio::sync::mpsc;

/// One token, good for some files.
struct Desk {
    token: &'static str,
    files: HashMap<BlobId, PathBuf>,
}

impl Tickets for Desk {
    fn redeem(&self, token: &str, blob: BlobId) -> FilesFuture<'_, Option<PathBuf>> {
        let file = (token == self.token)
            .then(|| self.files.get(&blob).cloned())
            .flatten();
        Box::pin(async move { file })
    }
}

struct Server {
    network: LanNetwork,
    dir: tempfile::TempDir,
    blob: BlobId,
    bytes: Vec<u8>,
}

/// Three megabytes that do not repeat, so that a misplaced chunk shows.
fn song() -> Vec<u8> {
    (0..3_000_000u32).map(|i| (i * 7 + i / 251) as u8).collect()
}

async fn server() -> Server {
    let network = LanNetwork::start(
        Identity::generate().unwrap(),
        Arc::new(MemoryPeers::new()),
        LanConfig {
            port: 0,
            ..LanConfig::default()
        },
    )
    .await
    .unwrap();
    let dir = tempfile::tempdir().unwrap();
    let bytes = song();
    let blob = BlobId(*blake3::hash(&bytes).as_bytes());
    let path = dir.path().join("song.flac");
    std::fs::write(&path, &bytes).unwrap();
    network.serve_tickets(Some(Arc::new(Desk {
        token: "good",
        files: [(blob, path)].into(),
    })));
    Server {
        network,
        dir,
        blob,
        bytes,
    }
}

impl Server {
    fn url(&self, token: &str, blob: BlobId) -> String {
        let port = self.network.local_addr().port();
        format!("https://127.0.0.1:{port}{}", ticket_path(token, blob))
    }

    fn job(&self, token: &str, name: &str) -> Job {
        Job {
            id: self.blob,
            url: self.url(token, self.blob),
            destination: self.dir.path().join("downloads").join(name),
            size: self.bytes.len() as u64,
        }
    }
}

async fn next(events: &mut mpsc::UnboundedReceiver<Event>) -> Event {
    tokio::time::timeout(Duration::from_secs(20), events.recv())
        .await
        .expect("no event")
        .expect("the downloader is gone")
}

#[tokio::test]
async fn a_file_is_downloaded_with_a_ticket() {
    let server = server().await;
    let (sender, mut events) = mpsc::unbounded_channel();
    let downloader = DesktopDownloader::new(sender);
    let job = server.job("good", "song.flac");
    downloader.submit(vec![job.clone()]);
    assert_eq!(next(&mut events).await, Event::Finished(server.blob));
    assert_eq!(std::fs::read(&job.destination).unwrap(), server.bytes);
    assert_eq!(downloader.active(), Some(vec![]));
}

#[tokio::test]
async fn a_bad_ticket_fails_and_leaves_no_file() {
    let server = server().await;
    let (sender, mut events) = mpsc::unbounded_channel();
    let downloader = DesktopDownloader::new(sender);
    let job = server.job("forged", "song.flac");
    downloader.submit(vec![job.clone()]);
    assert!(matches!(
        next(&mut events).await,
        Event::Failed { id, failure: Failure::Peer(_) } if id == server.blob
    ));
    assert!(!job.destination.exists());
}

#[tokio::test]
async fn a_file_larger_than_expected_is_cut_and_fails() {
    let server = server().await;
    let (sender, mut events) = mpsc::unbounded_channel();
    let downloader = DesktopDownloader::new(sender);
    let job = Job {
        size: 1_000,
        ..server.job("good", "song.flac")
    };
    downloader.submit(vec![job.clone()]);
    let Event::Failed {
        failure: Failure::Peer(reason),
        ..
    } = next(&mut events).await
    else {
        panic!("a file too large was kept");
    };
    assert!(reason.contains("larger"), "{reason}");
    assert!(!job.destination.exists());
}

#[tokio::test]
async fn an_unreachable_device_fails() {
    let server = server().await;
    let (sender, mut events) = mpsc::unbounded_channel();
    let downloader = DesktopDownloader::new(sender);
    // Nothing listens on port 9 of localhost.
    let job = Job {
        url: "https://127.0.0.1:9/t/good/00".to_owned(),
        ..server.job("good", "song.flac")
    };
    downloader.submit(vec![job]);
    assert!(matches!(
        next(&mut events).await,
        Event::Failed {
            failure: Failure::Peer(_),
            ..
        }
    ));
}

#[tokio::test]
async fn a_file_that_cannot_be_written_is_this_devices_failure() {
    let server = server().await;
    let (sender, mut events) = mpsc::unbounded_channel();
    let downloader = DesktopDownloader::new(sender);
    // Its folder would be under a file.
    let blocker = server.dir.path().join("a-file");
    std::fs::write(&blocker, b"").unwrap();
    let job = Job {
        destination: blocker.join("song.flac"),
        ..server.job("good", "song.flac")
    };
    downloader.submit(vec![job]);
    assert!(matches!(
        next(&mut events).await,
        Event::Failed {
            failure: Failure::Local(_),
            ..
        }
    ));
}

#[tokio::test]
async fn a_cancelled_job_ends_once_and_leaves_no_file() {
    let server = server().await;
    let (sender, mut events) = mpsc::unbounded_channel();
    let downloader = DesktopDownloader::new(sender);
    let job = server.job("good", "song.flac");
    // Submitted twice: one job.
    downloader.submit(vec![job.clone(), job.clone()]);
    assert_eq!(downloader.active(), Some(vec![server.blob]));
    downloader.cancel(&[server.blob]);
    assert_eq!(
        next(&mut events).await,
        Event::Failed {
            id: server.blob,
            failure: Failure::Cancelled
        }
    );
    assert_eq!(downloader.active(), Some(vec![]));
    // Nothing more comes for it.
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert!(events.try_recv().is_err());
    assert!(!job.destination.exists());
}

#[tokio::test]
async fn a_ticket_connection_reaches_nothing_else() {
    let server = server().await;
    let (sender, mut events) = mpsc::unbounded_channel();
    let downloader = DesktopDownloader::new(sender);
    let port = server.network.local_addr().port();
    for path in ["/ping", "/p/tape.replication/3", "/blob/00"] {
        let job = Job {
            url: format!("https://127.0.0.1:{port}{path}"),
            ..server.job("good", "other")
        };
        downloader.submit(vec![job]);
        let Event::Failed {
            failure: Failure::Peer(reason),
            ..
        } = next(&mut events).await
        else {
            panic!("{path} answered");
        };
        assert!(reason.contains("does not have"), "{path}: {reason}");
    }
}
