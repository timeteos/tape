//! Sending files between devices over localhost (ADR 0005).

#![cfg(feature = "lan")]

use std::collections::HashMap;
use std::net::{Ipv4Addr, SocketAddr};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use tape_core::ops::BlobId;
use tape_network::NetworkError;
use tape_network::files::{DownloadError, Files, FilesFuture};
use tape_network::identity::Identity;
use tape_network::lan::{LanConfig, LanNetwork, MemoryPeers};

struct Device {
    network: LanNetwork,
    peers: Arc<MemoryPeers>,
}

impl Device {
    async fn start() -> Self {
        let peers = Arc::new(MemoryPeers::new());
        let config = LanConfig {
            port: 0,
            connect_timeout: Duration::from_secs(2),
            request_timeout: Duration::from_secs(5),
        };
        let network = LanNetwork::start(Identity::generate().unwrap(), peers.clone(), config)
            .await
            .unwrap();
        Self { network, peers }
    }

    fn trust(&self, other: &Device) {
        let address = SocketAddr::from((Ipv4Addr::LOCALHOST, other.network.local_addr().port()));
        self.peers
            .trust(other.network.identity().key(), Some(address));
    }

    fn peer(&self) -> tape_network::PeerId {
        self.network.identity().peer_id()
    }
}

/// Files on disk, by blob id.
struct Folder(HashMap<BlobId, PathBuf>);

impl Files for Folder {
    fn locate(&self, blob: BlobId) -> FilesFuture<'_, Option<PathBuf>> {
        let path = self.0.get(&blob).cloned();
        Box::pin(async move { path })
    }
}

fn blob_of(bytes: &[u8]) -> BlobId {
    BlobId(*blake3::hash(bytes).as_bytes())
}

/// Three megabytes that do not repeat, so that a misplaced chunk shows.
fn song() -> Vec<u8> {
    (0..3_000_000u32).map(|i| (i * 7 + i / 251) as u8).collect()
}

struct Pair {
    laptop: Device,
    phone: Device,
    dir: tempfile::TempDir,
    blob: BlobId,
    bytes: Vec<u8>,
}

/// The laptop has `song.FLAC`; the phone and the laptop trust each other.
async fn pair() -> Pair {
    let laptop = Device::start().await;
    let phone = Device::start().await;
    laptop.trust(&phone);
    phone.trust(&laptop);
    let dir = tempfile::tempdir().unwrap();
    let bytes = song();
    let path = dir.path().join("song.FLAC");
    std::fs::write(&path, &bytes).unwrap();
    let blob = blob_of(&bytes);
    laptop
        .network
        .serve_files(Some(Arc::new(Folder([(blob, path)].into()))));
    Pair {
        laptop,
        phone,
        dir,
        blob,
        bytes,
    }
}

#[tokio::test]
async fn a_member_downloads_a_file_with_its_extension() {
    let pair = pair().await;
    let partial = pair.dir.path().join("download.part");
    let downloaded = pair
        .phone
        .network
        .download(&pair.laptop.peer(), pair.blob, &partial)
        .await
        .unwrap();
    assert_eq!(downloaded.extension.as_deref(), Some("flac"));
    assert_eq!(std::fs::read(&partial).unwrap(), pair.bytes);
}

#[tokio::test]
async fn an_interrupted_download_resumes_where_it_stopped() {
    let pair = pair().await;
    let partial = pair.dir.path().join("download.part");
    // A million bytes already here. They are deliberately not the file's:
    // only the rest is sent, so they stay.
    std::fs::write(&partial, vec![b'x'; 1_000_000]).unwrap();
    pair.phone
        .network
        .download(&pair.laptop.peer(), pair.blob, &partial)
        .await
        .unwrap();
    let received = std::fs::read(&partial).unwrap();
    assert_eq!(received.len(), pair.bytes.len());
    assert!(received[..1_000_000].iter().all(|byte| *byte == b'x'));
    assert_eq!(received[1_000_000..], pair.bytes[1_000_000..]);
}

#[tokio::test]
async fn a_partial_file_longer_than_the_peers_is_discarded() {
    let pair = pair().await;
    let partial = pair.dir.path().join("download.part");
    std::fs::write(&partial, vec![0; pair.bytes.len() + 1]).unwrap();
    let result = pair
        .phone
        .network
        .download(&pair.laptop.peer(), pair.blob, &partial)
        .await;
    assert!(matches!(result, Err(DownloadError::File(_))), "{result:?}");
    assert!(!partial.exists());
}

#[tokio::test]
async fn a_file_the_peer_does_not_have_is_not_found() {
    let pair = pair().await;
    let partial = pair.dir.path().join("download.part");
    let unknown = blob_of(b"another song");
    assert_eq!(
        pair.phone
            .network
            .download(&pair.laptop.peer(), unknown, &partial)
            .await,
        Err(DownloadError::NotFound)
    );
    // Nor anything at all once it stops sending files.
    pair.laptop.network.serve_files(None);
    assert_eq!(
        pair.phone
            .network
            .download(&pair.laptop.peer(), pair.blob, &partial)
            .await,
        Err(DownloadError::NotFound)
    );
}

#[tokio::test]
async fn a_device_that_is_not_trusted_gets_nothing() {
    let pair = pair().await;
    let stranger = Device::start().await;
    stranger.trust(&pair.laptop);
    let partial = pair.dir.path().join("stolen.part");
    let result = stranger
        .network
        .download(&pair.laptop.peer(), pair.blob, &partial)
        .await;
    assert!(
        matches!(
            result,
            Err(DownloadError::Network(
                NetworkError::Unreachable(_) | NetworkError::Timeout(_)
            ))
        ),
        "{result:?}"
    );
    let written = std::fs::read(&partial).unwrap_or_default();
    assert!(written.is_empty());
}

#[tokio::test]
async fn a_device_removed_on_an_open_connection_gets_nothing_more() {
    let pair = pair().await;
    let partial = pair.dir.path().join("first.part");
    pair.phone
        .network
        .download(&pair.laptop.peer(), pair.blob, &partial)
        .await
        .unwrap();
    // The laptop removes the phone; the connection is still open.
    pair.laptop
        .peers
        .forget(&pair.phone.network.identity().key());
    let partial = pair.dir.path().join("second.part");
    assert_eq!(
        pair.phone
            .network
            .download(&pair.laptop.peer(), pair.blob, &partial)
            .await,
        Err(DownloadError::Network(NetworkError::Unreachable(
            pair.laptop.peer()
        )))
    );
    assert!(std::fs::read(&partial).unwrap_or_default().is_empty());
}
