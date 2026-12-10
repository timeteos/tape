//! Scenario tests of the replication protocol over a simulated network.

mod common;

use std::collections::{BTreeSet, HashSet};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use common::{Node, device, record, tag};
use tape_core::ops::{Clock, MAX_CLOCK_LEAD_MS, OpId, OperationKind, TagId, Timestamp, TrackId};
use tape_network::sim::{SimConfig, SimNetwork};
use tape_replication::{
    LibraryId, MemoryLog, Progress, RemoteError, ReplicationError, ReplicatorConfig, Request,
    Response, Serving, SyncEvent,
};

#[tokio::test]
async fn two_devices_exchange_operations_in_both_directions() {
    let net = SimNetwork::new(1, SimConfig::RELIABLE);
    let a = Node::new(&net, "a");
    let b = Node::new(&net, "b");
    a.record(tag("jazz"));
    a.record(tag("rock"));
    b.record(tag("folk"));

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

    let tag_id = TagId(zeta.record(tag("g")).id);
    // The log does not check targets; any track id will do.
    let track = TrackId(OpId::new(device("zeta"), 99));
    let add = zeta.record(OperationKind::AddTagToTrack {
        track,
        tag: tag_id,
        position: tape_core::ops::Position::first(),
    });
    alpha.replicator.sync_with(&zeta.id).await.unwrap();
    let remove = alpha.record(OperationKind::RemoveTagFromTrack { track, tag: tag_id });

    beta.replicator.sync_with(&alpha.id).await.unwrap();

    assert_eq!(beta.ids(), alpha.ids());
    assert!(beta.position(add.id) < beta.position(remove.id));
    // Alpha wrote an Observed before the removal, so beta knows the removal
    // was written after seeing the addition.
    let observed = beta.position(remove.id) - 1;
    assert!(matches!(
        beta.log.operations()[observed].kind,
        OperationKind::Observed { .. }
    ));
}

/// "x" and "y" have clocks ten days ahead. The others hold back their
/// operations, and whatever depends on them, until their own clock catches
/// up, and both sides of a sync learn about it. Pages of two operations, so
/// that what is held back spans several pages.
#[tokio::test]
async fn operations_from_the_future_wait_until_the_clocks_catch_up() {
    const TEN_DAYS: u64 = 10 * 24 * 60 * 60 * 1000;
    let net = SimNetwork::new(1, SimConfig::RELIABLE);
    let pages = ReplicatorConfig { page_size: 2 };
    let now = Arc::new(AtomicU64::new(1_000));
    let clock = |offset: u64| {
        let now = now.clone();
        Arc::new(move || Timestamp(now.load(Ordering::SeqCst) + offset))
            as tape_replication::WallClock
    };
    let a = Node::with_wall_clock(&net, "a", pages, clock(0));
    let b = Node::with_wall_clock(&net, "b", pages, clock(0));
    let x = Node::with_wall_clock(&net, "x", pages, clock(TEN_DAYS));
    let y = Node::with_wall_clock(&net, "y", pages, clock(TEN_DAYS));
    x.log.set_wall(TEN_DAYS);
    y.log.set_wall(TEN_DAYS);

    a.record(tag("a1"));
    b.record(tag("b1"));
    y.record(tag("y1"));
    // b accepts nothing from y (y/1 is dated ten days ahead) and y is told;
    // y accepts b/1 (dates in the past are fine).
    let report = y.replicator.sync_with(&b.id).await.unwrap();
    assert_eq!(
        report.held_by_peer,
        [(device("y"), 1)].into_iter().collect()
    );
    assert_eq!(report.pulled, 1);
    assert_eq!(b.log.current_clock().get(device("y")), 0);

    for i in 0..3 {
        x.record(tag(&format!("x{i}")));
    }
    // y accepts x's operations (its clock is just as wrong), then writes
    // after them: an Observed covering x's operations, then a tag.
    y.replicator.sync_with(&x.id).await.unwrap();
    y.record(tag("y2"));

    // a pulls from y: b/1, relayed by y, is applied; everything from x and
    // y is held back. a's push to y still works.
    let report = a.replicator.sync_with(&y.id).await.unwrap();
    let held: Clock = [(device("x"), 3), (device("y"), 3)].into_iter().collect();
    assert_eq!(report.held, held);
    assert_eq!(report.pulled, 1);
    assert_eq!(a.log.current_clock().get(device("b")), 1);
    assert_eq!(a.log.current_clock().get(device("x")), 0);
    assert_eq!(a.log.current_clock().get(device("y")), 0);
    assert_eq!(report.pushed, 1);

    // y pushes to b again: b holds back the same operations, y is told, and
    // b receives a/1 through y.
    let report = y.replicator.sync_with(&b.id).await.unwrap();
    assert_eq!(report.held_by_peer, held);
    assert_eq!(b.log.current_clock().get(device("x")), 0);
    assert_eq!(b.log.current_clock().get(device("a")), 1);

    // Nine days later is not enough: the earliest of their operations is
    // still more than a day ahead.
    now.store(TEN_DAYS - MAX_CLOCK_LEAD_MS, Ordering::SeqCst);
    let report = a.replicator.sync_with(&y.id).await.unwrap();
    assert!(!report.held.is_empty());

    // Once the clocks catch up, everything is delivered.
    now.store(TEN_DAYS - MAX_CLOCK_LEAD_MS + 100, Ordering::SeqCst);
    let report = a.replicator.sync_with(&y.id).await.unwrap();
    assert!(report.held.is_empty());
    b.replicator.sync_with(&a.id).await.unwrap();
    assert_eq!(a.ids(), y.ids());
    assert_eq!(b.ids(), y.ids());
}

#[tokio::test]
async fn large_histories_travel_in_pages() {
    let net = SimNetwork::new(1, SimConfig::RELIABLE);
    let small_pages = ReplicatorConfig { page_size: 3 };
    let a = Node::with(&net, "a", "library", small_pages);
    let b = Node::with(&net, "b", "library", small_pages);
    for i in 0..10 {
        a.record(tag(&format!("a{i}")));
    }
    for i in 0..7 {
        b.record(tag(&format!("b{i}")));
    }

    let report = b.replicator.sync_with(&a.id).await.unwrap();

    assert_eq!((report.pulled, report.pushed), (10, 7));
    assert_eq!(a.ids(), b.ids());
}

/// What an app shows while syncing: the totals from the start, the counts
/// page by page, then the outcome.
#[tokio::test]
async fn activity_reports_progress_page_by_page_then_the_outcome() {
    let net = SimNetwork::new(1, SimConfig::RELIABLE);
    let small_pages = ReplicatorConfig { page_size: 3 };
    let a = Node::with(&net, "a", "library", small_pages);
    let b = Node::with(&net, "b", "library", small_pages);
    for i in 0..10 {
        a.record(tag(&format!("a{i}")));
    }
    for i in 0..7 {
        b.record(tag(&format!("b{i}")));
    }

    let mut activity = b.replicator.activity();
    let peer = a.id.clone();
    let recorder = tokio::spawn(async move {
        let mut seen = Vec::new();
        while activity.changed().await.is_ok() {
            let state = activity.borrow_and_update().get(&peer).cloned().unwrap();
            let done = state.running.is_none();
            seen.push(state);
            if done {
                break;
            }
        }
        seen
    });
    let report = b.replicator.sync_with(&a.id).await.unwrap();
    let seen = recorder.await.unwrap();

    let progress: Vec<Progress> = seen.iter().filter_map(|state| state.running).collect();
    // Pulled in pages of three, then pushed in pages of three. The next page
    // is pulled while one is appended, so a watcher may see two pages' counts
    // as one change.
    let received: Vec<u64> = progress.iter().map(|p| p.received).collect();
    assert!(
        received.contains(&3)
            && received.windows(2).all(|pair| pair[0] <= pair[1])
            && received.last() == Some(&10),
        "{progress:?}"
    );
    assert!(
        progress
            .iter()
            .all(|p| p.to_receive == 10 || p.to_receive == 0)
    );
    assert!(
        progress
            .iter()
            .all(|p| p.received <= p.to_receive && p.sent <= p.to_send)
    );
    assert!(progress.iter().any(|p| p.to_send == 7 && p.sent == 3));
    let last = seen.last().unwrap();
    assert_eq!(last.running, None);
    assert_eq!(last.last.as_ref().unwrap().result, Ok(report));
    assert!(last.last_heard.is_some());
}

/// The device a peer pulls from shows how far the pull is, and hears from it.
#[tokio::test]
async fn the_served_side_reports_the_pages_it_sends() {
    let net = SimNetwork::new(1, SimConfig::RELIABLE);
    let small_pages = ReplicatorConfig { page_size: 3 };
    let a = Node::with(&net, "a", "library", small_pages);
    let b = Node::with(&net, "b", "library", small_pages);
    for i in 0..10 {
        a.record(tag(&format!("a{i}")));
    }

    let mut activity = a.replicator.activity();
    let peer = b.id.clone();
    let recorder = tokio::spawn(async move {
        let mut seen = Vec::new();
        while activity.changed().await.is_ok() {
            let state = activity.borrow_and_update().get(&peer).cloned().unwrap();
            let done = state.serving.is_none()
                && seen
                    .iter()
                    .any(|s: &tape_replication::PeerActivity| s.serving.is_some());
            seen.push(state);
            if done {
                break;
            }
        }
        seen
    });
    b.replicator.sync_with(&a.id).await.unwrap();
    let seen = recorder.await.unwrap();

    let serving: Vec<Serving> = seen.iter().filter_map(|state| state.serving).collect();
    assert!(
        serving.iter().any(|p| p.sent == 3 && p.to_send == 10),
        "{serving:?}"
    );
    assert!(serving.iter().all(|p| p.sent <= p.to_send));
    let last = seen.last().unwrap();
    assert_eq!(last.serving, None);
    assert!(last.last_heard.is_some());
}

#[tokio::test]
async fn a_peer_serving_another_library_is_rejected() {
    let net = SimNetwork::new(1, SimConfig::RELIABLE);
    let a = Node::with(&net, "a", "jazz", ReplicatorConfig::default());
    let b = Node::with(&net, "b", "work", ReplicatorConfig::default());
    a.record(tag("x"));

    let error = a.replicator.sync_with(&b.id).await.unwrap_err();

    assert_eq!(
        error,
        ReplicationError::Remote(RemoteError::WrongLibrary {
            served: LibraryId::from("work")
        })
    );
    assert!(b.ids().is_empty());
    // A request for another library is not hearing from a member of this one.
    let a_on_b = b.replicator.activity().borrow().get(&a.id).cloned();
    assert_eq!(a_on_b.and_then(|activity| activity.last_heard), None);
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
        a.record(tag(&format!("a{i}")));
    }

    a.replicator.sync_with(&b.id).await.unwrap();

    let ops = b.log.operations();
    let unique: HashSet<_> = ops.iter().map(|op| op.id).collect();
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
        a.record(tag(&format!("a{i}")));
        c.record(tag(&format!("c{i}")));
    }
    // c already knows some of a's operations, so both push overlapping sets.
    c.replicator.sync_with(&a.id).await.unwrap();
    a.record(tag("late"));

    let (first, second) =
        tokio::join!(a.replicator.sync_with(&b.id), c.replicator.sync_with(&b.id));
    first.unwrap();
    second.unwrap();

    let expected: BTreeSet<OpId> = a.ids().union(&c.ids()).copied().collect();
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
    b.record(tag("b"));
    c.record(tag("c"));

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
    let author = MemoryLog::new(device("a"));
    let first = record(&author, tag("one"));
    let second = record(&author, tag("two"));
    let third = record(&author, tag("three"));

    let response = b
        .replicator
        .handle(
            &tape_network::PeerId::from("a"),
            Request::Push {
                library: "library".into(),
                operations: vec![first.clone(), third.clone(), second],
                held: Clock::new(),
            },
        )
        .await;

    let mut expected_clock = Clock::new();
    expected_clock.observe(first.id);
    assert_eq!(
        response,
        Response::Pushed {
            clock: expected_clock,
            stopped_at: Some(third.id),
            held: Clock::new(),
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
    let response = Response::decode(&bytes).unwrap();
    assert!(matches!(
        response,
        Response::Error(RemoteError::BadRequest(_))
    ));
}
