//! Scenario tests of the replication protocol over a simulated network.

mod common;

use std::collections::{BTreeSet, HashSet};

use common::{Node, tag};
use tape_core::legacy::{OpId, OperationKind, VersionVector};
use tape_network::sim::{SimConfig, SimNetwork};
use tape_replication::{
    LibraryId, MemoryLog, RemoteError, ReplicationError, ReplicatorConfig, Request, Response,
    SyncEvent,
};

#[tokio::test]
async fn two_devices_exchange_operations_in_both_directions() {
    let net = SimNetwork::new(1, SimConfig::RELIABLE);
    let a = Node::new(&net, "a");
    let b = Node::new(&net, "b");
    a.log.record(tag("jazz"));
    a.log.record(tag("rock"));
    b.log.record(tag("folk"));

    let report = a.replicator.sync_with(&b.id).await.unwrap();

    assert_eq!((report.pulled, report.pushed), (1, 2));
    assert_eq!(a.ids(), b.ids());
    assert_eq!(a.log.current_clock(), b.log.current_clock());
    // Nothing left to exchange.
    let again = b.replicator.sync_with(&a.id).await.unwrap();
    assert_eq!((again.pulled, again.pushed), (0, 0));
}

/// The protocol half of the "relayed remove" divergence (ADR 0001): zeta
/// tags a track, alpha removes the tag after seeing it, beta only talks to
/// alpha. Beta must receive the addition before the removal that cancels it,
/// even though "alpha" sorts before "zeta".
#[tokio::test]
async fn a_relayed_removal_arrives_after_the_addition_it_cancels() {
    let net = SimNetwork::new(1, SimConfig::RELIABLE);
    let zeta = Node::new(&net, "zeta");
    let alpha = Node::new(&net, "alpha");
    let beta = Node::new(&net, "beta");

    zeta.log.record(tag("g"));
    let add = zeta.log.record(OperationKind::AddTagToTrack {
        track_id: "t1".into(),
        tag_id: "g".into(),
    });
    alpha.replicator.sync_with(&zeta.id).await.unwrap();
    let remove = alpha.log.record(OperationKind::RemoveTagFromTrack {
        track_id: "t1".into(),
        tag_id: "g".into(),
        removed_adds: BTreeSet::from([add.id.clone()]),
    });

    beta.replicator.sync_with(&alpha.id).await.unwrap();

    assert_eq!(beta.ids(), alpha.ids());
    assert!(beta.position(&add.id) < beta.position(&remove.id));
}

#[tokio::test]
async fn large_histories_travel_in_pages() {
    let net = SimNetwork::new(1, SimConfig::RELIABLE);
    let small_pages = ReplicatorConfig { page_size: 3 };
    let a = Node::with(&net, "a", "library", small_pages);
    let b = Node::with(&net, "b", "library", small_pages);
    for i in 0..10 {
        a.log.record(tag(&format!("a{i}")));
    }
    for i in 0..7 {
        b.log.record(tag(&format!("b{i}")));
    }

    let report = b.replicator.sync_with(&a.id).await.unwrap();

    assert_eq!((report.pulled, report.pushed), (10, 7));
    assert_eq!(a.ids(), b.ids());
}

#[tokio::test]
async fn a_peer_serving_another_library_is_rejected() {
    let net = SimNetwork::new(1, SimConfig::RELIABLE);
    let a = Node::with(&net, "a", "jazz", ReplicatorConfig::default());
    let b = Node::with(&net, "b", "work", ReplicatorConfig::default());
    a.log.record(tag("x"));

    let error = a.replicator.sync_with(&b.id).await.unwrap_err();

    assert_eq!(
        error,
        ReplicationError::Remote(RemoteError::WrongLibrary {
            served: LibraryId::from("work")
        })
    );
    assert!(b.ids().is_empty());
}

#[tokio::test]
async fn duplicated_requests_do_not_duplicate_operations() {
    let net = SimNetwork::new(
        1,
        SimConfig {
            duplication: 1.0,
            ..SimConfig::RELIABLE
        },
    );
    let a = Node::with(&net, "a", "library", ReplicatorConfig { page_size: 2 });
    let b = Node::new(&net, "b");
    for i in 0..5 {
        a.log.record(tag(&format!("a{i}")));
    }

    a.replicator.sync_with(&b.id).await.unwrap();

    let ops = b.log.operations();
    let unique: HashSet<_> = ops.iter().map(|op| op.id.clone()).collect();
    assert_eq!(ops.len(), 5);
    assert_eq!(unique.len(), 5);
}

#[tokio::test]
async fn concurrent_syncs_into_the_same_device_are_safe() {
    let net = SimNetwork::new(1, SimConfig::RELIABLE);
    let pages = ReplicatorConfig { page_size: 2 };
    let a = Node::with(&net, "a", "library", pages);
    let b = Node::with(&net, "b", "library", pages);
    let c = Node::with(&net, "c", "library", pages);
    for i in 0..6 {
        a.log.record(tag(&format!("a{i}")));
        c.log.record(tag(&format!("c{i}")));
    }
    // c already knows some of a's operations, so both push overlapping sets.
    c.replicator.sync_with(&a.id).await.unwrap();
    a.log.record(tag("late"));

    let (first, second) =
        tokio::join!(a.replicator.sync_with(&b.id), c.replicator.sync_with(&b.id));
    first.unwrap();
    second.unwrap();

    let expected: BTreeSet<OpId> = a.ids().union(&c.ids()).cloned().collect();
    assert_eq!(b.ids(), expected);
    assert_eq!(b.log.operations().len(), expected.len());
}

#[tokio::test]
async fn sync_all_reports_each_reachable_peer() {
    let net = SimNetwork::new(1, SimConfig::RELIABLE);
    let a = Node::new(&net, "a");
    let b = Node::new(&net, "b");
    let c = Node::new(&net, "c");
    let _lonely = Node::new(&net, "d");
    net.partition(&a.id, &"d".into());
    b.log.record(tag("b"));
    c.log.record(tag("c"));

    let mut events = a.replicator.sync_all();
    let mut seen = Vec::new();
    while let Some(event) = events.recv().await {
        seen.push(event);
    }

    let finished: Vec<_> = seen
        .iter()
        .filter_map(|event| match event {
            SyncEvent::Finished { peer, .. } => Some(peer.0.as_str()),
            _ => None,
        })
        .collect();
    assert_eq!(finished, vec!["b", "c"]);
    assert_eq!(seen.len(), 4);
    assert_eq!(a.ids().len(), 2);
}

/// The server side can be driven without any network at all.
#[tokio::test]
async fn a_push_stops_at_the_first_operation_whose_dependencies_are_missing() {
    let net = SimNetwork::new(1, SimConfig::RELIABLE);
    let b = Node::new(&net, "b");
    let author = MemoryLog::new("a");
    let first = author.record(tag("one"));
    let second = author.record(tag("two"));
    let third = author.record(tag("three"));

    let response = b
        .replicator
        .handle(Request::Push {
            library: "library".into(),
            operations: vec![first.clone(), third.clone(), second],
        })
        .await;

    let mut expected_clock = VersionVector::default();
    expected_clock.observe(&first.id);
    assert_eq!(
        response,
        Response::Pushed {
            clock: expected_clock,
            stopped_at: Some(third.id),
        }
    );
    assert_eq!(b.log.operations(), vec![first]);
}

#[tokio::test]
async fn garbage_from_a_peer_is_answered_with_an_error() {
    use tape_network::Network;

    let net = SimNetwork::new(1, SimConfig::RELIABLE);
    let _b = Node::new(&net, "b");
    let raw = net.add_node("raw");

    let bytes = raw
        .request(&"b".into(), tape_replication::PROTOCOL, b"{oops".to_vec())
        .await
        .unwrap();
    let response: Response = serde_json::from_slice(&bytes).unwrap();
    assert!(matches!(
        response,
        Response::Error(RemoteError::BadRequest(_))
    ));
}
