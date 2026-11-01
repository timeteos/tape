#![allow(dead_code)]

use std::collections::BTreeSet;
use std::sync::Arc;

use tape_core::legacy::{OpId, OperationKind, Tag};
use tape_network::PeerId;
use tape_network::sim::{SimNetwork, SimNode};
use tape_replication::{LibraryId, MemoryLog, Replicator, ReplicatorConfig};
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
        let network = Arc::new(net.add_node(name));
        let log = Arc::new(MemoryLog::new(name));
        let replicator = Arc::new(
            Replicator::new(LibraryId::from(library), log.clone(), network).with_config(config),
        );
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

    pub fn position(&self, id: &OpId) -> usize {
        self.log
            .operations()
            .iter()
            .position(|op| &op.id == id)
            .unwrap_or_else(|| panic!("{} does not have {id:?}", self.id))
    }
}

pub fn tag(name: &str) -> OperationKind {
    OperationKind::RegisterTag {
        tag: Tag {
            id: name.into(),
            name: name.to_owned(),
        },
    }
}
