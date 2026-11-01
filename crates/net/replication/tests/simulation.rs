//! Randomized simulation: several devices edit and sync while the network
//! partitions, loses requests and responses, and duplicates requests.
//!
//! For every seed it checks that
//! - honest peers never report a protocol or storage error, only network
//!   failures (a causality violation would surface as a storage error, since
//!   `MemoryLog` refuses out-of-order appends);
//! - once the network heals and everyone syncs, every device holds exactly
//!   the operations that were created, each once, in a causal order (each
//!   operation after its whole basis, checked independently of the
//!   readiness rule the protocol uses).
//!
//! A failure prints its seed; rerun it alone with `SIM_SEED=<seed>`.

mod common;

use std::collections::BTreeSet;

use common::{Node, tag};
use tape_core::ops::{Bases, Clock, OpId, Timestamp};
use tape_network::sim::{SimConfig, SimNetwork, SimRng};
use tape_replication::{ReplicationError, ReplicatorConfig, select_ready};

const DEVICES: usize = 4;
const STEPS: usize = 200;
const SEEDS: u64 = 300;

const FAULTS: SimConfig = SimConfig {
    request_loss: 0.1,
    response_loss: 0.1,
    duplication: 0.1,
};

#[tokio::test]
async fn logs_converge_under_partitions_and_message_faults() {
    let seeds: Vec<u64> = match std::env::var("SIM_SEED") {
        Ok(seed) => vec![seed.parse().expect("SIM_SEED must be a number")],
        Err(_) => (0..SEEDS).collect(),
    };
    for seed in seeds {
        simulate(seed).await;
    }
}

fn check_sync_error(seed: u64, result: Result<tape_replication::SyncReport, ReplicationError>) {
    if let Err(error) = result {
        assert!(
            matches!(error, ReplicationError::Network(_)),
            "seed {seed}: honest peers produced a non-network error: {error}"
        );
    }
}

async fn simulate(seed: u64) {
    let net = SimNetwork::new(seed, FAULTS);
    let mut rng = SimRng::new(seed.wrapping_mul(0x9E37_79B9).wrapping_add(17));
    let nodes: Vec<Node> = (0..DEVICES)
        .map(|i| {
            let config = ReplicatorConfig {
                page_size: 1 + rng.below(4) as u32,
            };
            Node::with(&net, &format!("d{i}"), "library", config)
        })
        .collect();
    let mut created = BTreeSet::<OpId>::new();

    for step in 0..STEPS {
        let a = rng.below(DEVICES);
        let b = (a + 1 + rng.below(DEVICES - 1)) % DEVICES;
        match rng.below(100) {
            0..45 => {
                let written = nodes[a]
                    .log
                    .write(tag(&format!("s{seed}-{step}")))
                    .expect("the fake clock never runs behind");
                created.extend(written.iter().map(|op| op.id));
            }
            45..80 => {
                let result = nodes[a].replicator.sync_with(&nodes[b].id).await;
                check_sync_error(seed, result);
            }
            80..88 => {
                let c = (b + 1 + rng.below(DEVICES - 1)) % DEVICES;
                let (first, second) = tokio::join!(
                    nodes[a].replicator.sync_with(&nodes[b].id),
                    nodes[c].replicator.sync_with(&nodes[b].id),
                );
                check_sync_error(seed, first);
                check_sync_error(seed, second);
            }
            88..94 => net.partition(&nodes[a].id, &nodes[b].id),
            _ => net.heal(&nodes[a].id, &nodes[b].id),
        }
    }

    net.heal_all();
    net.set_config(SimConfig::RELIABLE);
    for a in &nodes {
        for b in &nodes {
            if a.id != b.id {
                a.replicator
                    .sync_with(&b.id)
                    .await
                    .unwrap_or_else(|error| panic!("seed {seed}: final sync failed: {error}"));
            }
        }
    }

    for node in &nodes {
        let operations = node.log.operations();
        assert_eq!(
            node.ids(),
            created,
            "seed {seed}: {} has the wrong operations",
            node.id
        );
        assert_eq!(
            operations.len(),
            created.len(),
            "seed {seed}: {} has duplicates",
            node.id
        );
        let replay = select_ready(&Clock::new(), Clock::new(), operations, Timestamp(u64::MAX));
        assert_eq!(
            replay.stopped_at, None,
            "seed {seed}: {} order is not causal",
            node.id
        );
        // Independently of the readiness rule: every operation comes after
        // its whole basis (its author's latest Observed and previous
        // operations).
        let mut seen = Clock::new();
        let mut bases = Bases::new();
        for operation in node.log.operations() {
            assert!(
                seen.covers(&bases.basis(&operation)),
                "seed {seed}: {} has {} before part of its basis",
                node.id,
                operation.id
            );
            seen.observe(operation.id);
            bases.record(&operation);
        }
    }
}
