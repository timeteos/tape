use super::*;
use tape_core::ops::{Clock, DeviceId, Timestamp};
use tape_replication::{LibraryId, Outcome, Progress, Serving};

const NOW: u64 = 10_000_000;
const LONG_AGO: u64 = NOW - 3 * 60_000;

fn ok(at: u64, report: SyncReport) -> Outcome {
    Outcome {
        at: Timestamp(at),
        result: Ok(report),
    }
}

fn failed(at: u64, error: ReplicationError) -> Outcome {
    Outcome {
        at: Timestamp(at),
        result: Err(error),
    }
}

fn heard(at: u64) -> Option<Timestamp> {
    Some(Timestamp(at))
}

#[test]
fn activity_becomes_each_device_state_and_reachability() {
    let phone = PeerId::from("00000000000000aa");
    let tablet = PeerId::from("00000000000000bb");
    let mut last_synced = HashMap::new();

    // The phone synced; the tablet, never synced, is being paired.
    let activity: Activity = [
        (
            phone.clone(),
            PeerActivity {
                last: Some(ok(1_000, SyncReport::default())),
                last_heard: heard(NOW),
                ..PeerActivity::default()
            },
        ),
        (
            tablet.clone(),
            PeerActivity {
                running: Some(Progress {
                    received: 3,
                    to_receive: 10,
                    ..Progress::default()
                }),
                last_heard: heard(NOW),
                ..PeerActivity::default()
            },
        ),
    ]
    .into();
    let (shown, changed) = device_sync(&activity, &mut last_synced, NOW);
    assert!(changed);
    assert_eq!(
        shown[&phone.0],
        DeviceSyncViewModel {
            state: SyncState::LastSynced(Some(1_000)),
            reachability: Reachability::Reachable,
            last_synced_at_ms: Some(1_000),
        }
    );
    assert_eq!(shown[&tablet.0].state, SyncState::Pairing { percent: 30 });
    assert_eq!(shown[&tablet.0].reachability, Reachability::Reachable);

    // The phone left the network: not an error, its last sync is still
    // known. The tablet's clock is a week ahead.
    let mut held = Clock::new();
    held.set(DeviceId(0xbb), 4);
    let activity: Activity = [
        (
            phone.clone(),
            PeerActivity {
                last: Some(failed(
                    2_000,
                    ReplicationError::Network(NetworkError::Unreachable(phone.clone())),
                )),
                last_heard: heard(LONG_AGO),
                ..PeerActivity::default()
            },
        ),
        (
            tablet.clone(),
            PeerActivity {
                last: Some(ok(
                    2_000,
                    SyncReport {
                        held,
                        ..SyncReport::default()
                    },
                )),
                last_heard: heard(NOW),
                ..PeerActivity::default()
            },
        ),
    ]
    .into();
    let (shown, changed) = device_sync(&activity, &mut last_synced, NOW);
    assert!(changed);
    assert_eq!(
        shown[&phone.0],
        DeviceSyncViewModel {
            state: SyncState::LastSynced(Some(1_000)),
            reachability: Reachability::Unreachable,
            last_synced_at_ms: Some(1_000),
        }
    );
    assert_eq!(
        shown[&tablet.0],
        DeviceSyncViewModel {
            state: SyncState::Error("A clock is ahead: check the dates".into()),
            reachability: Reachability::Failing,
            last_synced_at_ms: Some(2_000),
        }
    );
}

#[test]
fn a_device_pulling_from_this_one_shows_as_syncing_while_it_asks_for_pages() {
    let phone = PeerId::from("00000000000000aa");
    let serving = PeerActivity {
        serving: Some(Serving {
            sent: 50,
            to_send: 200,
            at: Timestamp(NOW),
        }),
        last_heard: heard(NOW),
        ..PeerActivity::default()
    };
    let mut last_synced = HashMap::new();
    let activity: Activity = [(phone.clone(), serving.clone())].into();
    let (shown, _) = device_sync(&activity, &mut last_synced, NOW);
    assert_eq!(shown[&phone.0].state, SyncState::Pairing { percent: 25 });

    last_synced.insert(phone.clone(), 1_000);
    let (shown, _) = device_sync(&activity, &mut last_synced, NOW);
    assert_eq!(shown[&phone.0].state, SyncState::Syncing);

    // It stopped halfway, though it is still heard from.
    let activity: Activity = [(
        phone.clone(),
        PeerActivity {
            serving: Some(Serving {
                sent: 50,
                to_send: 200,
                at: Timestamp(NOW - 60_000),
            }),
            ..serving
        },
    )]
    .into();
    let (shown, _) = device_sync(&activity, &mut last_synced, NOW);
    assert_eq!(
        shown[&phone.0],
        DeviceSyncViewModel {
            state: SyncState::LastSynced(Some(1_000)),
            reachability: Reachability::Reachable,
            last_synced_at_ms: Some(1_000),
        }
    );
}

/// The inviter's own sync fails while the device it paired is still in
/// onboarding, which serves nothing yet, but pulls from it.
#[test]
fn a_failure_counts_until_the_device_is_heard_from_again() {
    let phone = PeerId::from("00000000000000aa");
    let not_open = |heard_at: u64| -> Activity {
        [(
            phone.clone(),
            PeerActivity {
                last: Some(failed(
                    NOW - 10_000,
                    ReplicationError::Network(NetworkError::NoHandler {
                        peer: phone.clone(),
                        protocol: tape_replication::PROTOCOL,
                    }),
                )),
                last_heard: heard(heard_at),
                ..PeerActivity::default()
            },
        )]
        .into()
    };
    let mut last_synced = HashMap::new();
    let (shown, _) = device_sync(&not_open(NOW - 20_000), &mut last_synced, NOW);
    assert_eq!(
        shown[&phone.0],
        DeviceSyncViewModel {
            state: SyncState::Error("The library is not open there".into()),
            reachability: Reachability::Failing,
            last_synced_at_ms: None,
        }
    );
    let (shown, _) = device_sync(&not_open(NOW - 1_000), &mut last_synced, NOW);
    assert_eq!(
        shown[&phone.0],
        DeviceSyncViewModel {
            state: SyncState::LastSynced(None),
            reachability: Reachability::Reachable,
            last_synced_at_ms: None,
        }
    );
}

#[test]
fn a_device_that_stops_answering_is_unreachable_at_once() {
    let phone = PeerId::from("00000000000000aa");
    let gone = |heard_at: u64| -> Activity {
        [(
            phone.clone(),
            PeerActivity {
                last: Some(failed(
                    NOW - 1_000,
                    ReplicationError::Network(NetworkError::Unreachable(phone.clone())),
                )),
                last_heard: heard(heard_at),
                ..PeerActivity::default()
            },
        )]
        .into()
    };
    let mut last_synced = HashMap::new();
    let (shown, _) = device_sync(&gone(NOW - 5_000), &mut last_synced, NOW);
    assert_eq!(shown[&phone.0].reachability, Reachability::Unreachable);
    // It asked this device for something since.
    let (shown, _) = device_sync(&gone(NOW - 500), &mut last_synced, NOW);
    assert_eq!(shown[&phone.0].reachability, Reachability::Reachable);
}

#[test]
fn only_failures_of_a_reached_device_are_errors() {
    let peer = PeerId::from("00000000000000aa");
    for error in [
        ReplicationError::Network(NetworkError::Unreachable(peer.clone())),
        ReplicationError::Network(NetworkError::Timeout(peer.clone())),
    ] {
        assert_eq!(error_text(&Err(error)), None);
    }
    for (error, text) in [
        (ReplicationError::Interrupted, "The sync was interrupted"),
        (
            ReplicationError::Remote(RemoteError::WrongLibrary {
                served: LibraryId::from("other"),
            }),
            "The library is not open there",
        ),
        (
            ReplicationError::Protocol("bad".into()),
            "protocol violation: bad",
        ),
    ] {
        assert_eq!(error_text(&Err(error)).as_deref(), Some(text));
    }
    assert_eq!(error_text(&Ok(SyncReport::default())), None);
}

#[test]
fn statuses_are_worked_out_again_when_the_first_device_expires() {
    let activity: Activity = [
        (
            PeerId::from("00000000000000aa"),
            PeerActivity {
                last_heard: heard(NOW - 100_000),
                ..PeerActivity::default()
            },
        ),
        (
            PeerId::from("00000000000000bb"),
            PeerActivity {
                last_heard: heard(NOW - 10_000),
                ..PeerActivity::default()
            },
        ),
        (
            PeerId::from("00000000000000cc"),
            PeerActivity {
                last_heard: heard(LONG_AGO),
                ..PeerActivity::default()
            },
        ),
    ]
    .into();
    assert_eq!(
        next_expiry(&activity, NOW),
        Some(Duration::from_millis(20_000))
    );
    let mut pulling = activity.clone();
    pulling.insert(
        PeerId::from("00000000000000dd"),
        PeerActivity {
            serving: Some(Serving {
                sent: 1,
                to_send: 2,
                at: Timestamp(NOW - 25_000),
            }),
            ..PeerActivity::default()
        },
    );
    assert_eq!(
        next_expiry(&pulling, NOW),
        Some(Duration::from_millis(5_000))
    );
    assert_eq!(next_expiry(&Activity::new(), NOW), None);
}
