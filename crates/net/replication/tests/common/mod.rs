#![allow(dead_code)]

use std::collections::BTreeSet;
use std::sync::Arc;

use tape_core::ops::{DeviceId, OpId, Operation, OperationKind};
use tape_network::PeerId;
use tape_network::sim::{SimNetwork, SimNode};
use tape_replication::{LibraryId, MemoryLog, Replicator, ReplicatorConfig, WallClock};
use tokio::task::JoinHandle;

pub type SimReplicator = Replicator<MemoryLog, SimNode>;

pub struct Node {
    pub id: PeerId,
    pub log: Arc<MemoryLog>,
    pub replicator: Arc<SimReplicator>,
    server: JoinHandle<()>,
}

impl Drop for Node {
    fn drop(&mut self) {
        self.server.abort();
    }
}

impl Node {
    pub fn new(net: &SimNetwork, name: &str) -> Self {
        Self::with(net, name, "library", ReplicatorConfig::default())
    }

    pub fn with(net: &SimNetwork, name: &str, library: &str, config: ReplicatorConfig) -> Self {
        Self::build(net, name, library, config, None)
    }

    /// A node whose replicator reads `wall_clock` instead of the system's.
    pub fn with_wall_clock(
        net: &SimNetwork,
        name: &str,
        config: ReplicatorConfig,
        wall_clock: WallClock,
    ) -> Self {
        Self::build(net, name, "library", config, Some(wall_clock))
    }

    fn build(
        net: &SimNetwork,
        name: &str,
        library: &str,
        config: ReplicatorConfig,
        wall_clock: Option<WallClock>,
    ) -> Self {
        let network = Arc::new(net.add_node(name));
        let log = Arc::new(MemoryLog::new(device(name)));
        let mut replicator =
            Replicator::new(LibraryId::from(library), log.clone(), network).with_config(config);
        if let Some(wall_clock) = wall_clock {
            replicator = replicator.with_wall_clock(wall_clock);
        }
        let replicator = Arc::new(replicator);
        let server = replicator.start_server();
        Self {
            id: PeerId::from(name),
            log,
            replicator,
            server,
        }
    }

    pub fn ids(&self) -> BTreeSet<OpId> {
        self.log.operations().into_iter().map(|op| op.id).collect()
    }

    pub fn position(&self, id: OpId) -> usize {
        self.log
            .operations()
            .iter()
            .position(|op| op.id == id)
            .unwrap_or_else(|| panic!("{} does not have {id}", self.id))
    }

    /// A local user action; returns the operation (not an `Observed` that
    /// may precede it).
    pub fn record(&self, kind: OperationKind) -> Operation {
        record(&self.log, kind)
    }
}

pub fn record(log: &MemoryLog, kind: OperationKind) -> Operation {
    log.write(kind)
        .expect("the fake clock never runs behind")
        .pop()
        .expect("write returns the operation")
}

/// A stable device id for a test node name.
pub fn device(name: &str) -> DeviceId {
    // FNV-1a.
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in name.bytes() {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(0x0100_0000_01b3);
    }
    DeviceId(hash)
}

pub fn track(title: &str) -> OperationKind {
    OperationKind::RegisterTrack(tape_core::ops::NewTrack {
        blob: tape_core::BlobId([6; 32]),
        size: 1,
        duration_seconds: 1,
        title: title.to_owned(),
        artist: "artist".to_owned(),
        album: None,
        album_artist: None,
        artist_sort_name: None,
        album_artist_sort_name: None,
        track_number: None,
        disc_number: None,
        year: None,
        lyrics: None,
        timed_lyrics: None,
        cover: None,
        loudness: None,
    })
}

pub fn tag(name: &str) -> OperationKind {
    OperationKind::RegisterTag {
        name: name.to_owned(),
        image: tape_core::ops::Cover {
            blob: tape_core::BlobId([5; 32]),
            size: 77,
        },
    }
}
