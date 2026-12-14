//! What the devices list shows of each other device: its [`SyncState`] and
//! its [`Reachability`], from the replicator's activity. Decided here only,
//! so that the list, the dot beside each device and the downloads agree.

use std::collections::HashMap;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use tape_core::ops::Timestamp;
use tape_network::{NetworkError, PeerId};
use tape_replication::{Activity, PeerActivity, RemoteError, ReplicationError, SyncReport};

use crate::{DeviceSyncViewModel, Reachability, SyncState};

/// A device heard from within this long is reachable. Every member is
/// synced with at least every `SYNC_INTERVAL`, which hears from it.
const REACHABLE_FOR: Duration = Duration::from_secs(120);
/// A peer pulling pages asks for the next one at once; one that has not
/// for this long has stopped.
const PULL_GAP: Duration = Duration::from_secs(30);

pub(crate) fn now_ms() -> u64 {
    let elapsed = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default();
    u64::try_from(elapsed.as_millis()).unwrap_or(u64::MAX)
}

/// Each device's status by peer id, at `now_ms`. `last_synced` remembers
/// each peer's last success across attempts and restarts, since the
/// activity only keeps the last outcome. Returns the statuses and whether
/// `last_synced` changed.
pub(crate) fn device_sync(
    activity: &Activity,
    last_synced: &mut HashMap<PeerId, u64>,
    now_ms: u64,
) -> (HashMap<String, DeviceSyncViewModel>, bool) {
    let mut changed = false;
    let mut statuses = initial_device_sync(last_synced);
    for (peer, peer_activity) in activity {
        if let Some(outcome) = &peer_activity.last
            && outcome.result.is_ok()
            && last_synced.insert(peer.clone(), outcome.at.0) != Some(outcome.at.0)
        {
            changed = true;
        }
        let status = peer_status(peer_activity, last_synced.get(peer).copied(), now_ms);
        statuses.insert(peer.0.clone(), status);
    }
    (statuses, changed)
}

/// The statuses before anything is heard in this session: the remembered
/// last syncs, every device unreachable.
pub(crate) fn initial_device_sync(
    last_synced: &HashMap<PeerId, u64>,
) -> HashMap<String, DeviceSyncViewModel> {
    last_synced
        .iter()
        .map(|(peer, &at_ms)| {
            let status = DeviceSyncViewModel {
                state: SyncState::LastSynced(Some(at_ms)),
                reachability: Reachability::Unreachable,
                last_synced_at_ms: Some(at_ms),
            };
            (peer.0.clone(), status)
        })
        .collect()
}

/// When something shown will change with time alone: a device heard from
/// stops being reachable, a pull stops being shown. `None` when nothing
/// will.
pub(crate) fn next_expiry(activity: &Activity, now_ms: u64) -> Option<Duration> {
    let heard = (activity.values())
        .filter_map(|peer| peer.last_heard)
        .map(|at| at.0.saturating_add(REACHABLE_FOR.as_millis() as u64));
    let pulls = (activity.values())
        .filter_map(|peer| peer.serving)
        .map(|serving| serving.at.0.saturating_add(PULL_GAP.as_millis() as u64));
    heard
        .chain(pulls)
        .filter(|&expires| expires > now_ms)
        .min()
        .map(|expires| Duration::from_millis(expires - now_ms))
}

fn peer_status(
    activity: &PeerActivity,
    last_synced: Option<u64>,
    now_ms: u64,
) -> DeviceSyncViewModel {
    let recently =
        |at: Timestamp, within: Duration| now_ms.saturating_sub(at.0) < within.as_millis() as u64;
    // A failed sync counts until the device is heard from again: a request
    // for this library shows it open there.
    let outcome = activity.last.as_ref().filter(|outcome| {
        outcome.result.is_ok() || activity.last_heard.is_none_or(|at| at <= outcome.at)
    });
    let error = outcome.and_then(|outcome| error_text(&outcome.result));
    let unanswered = outcome.is_some_and(|outcome| outcome.result.is_err()) && error.is_none();
    let heard = activity
        .last_heard
        .is_some_and(|at| recently(at, REACHABLE_FOR));
    // A peer that stopped pulling halfway leaves its progress behind.
    let serving = activity
        .serving
        .filter(|serving| recently(serving.at, PULL_GAP));

    let reachability = if error.is_some() {
        Reachability::Failing
    } else if heard && !unanswered {
        Reachability::Reachable
    } else {
        Reachability::Unreachable
    };
    let state = if activity.running.is_none() && serving.is_none() {
        match error {
            Some(message) => SyncState::Error(message),
            None => SyncState::LastSynced(last_synced),
        }
    } else if last_synced.is_some() {
        SyncState::Syncing
    } else {
        let running = activity.running.map(|progress| {
            percent(
                progress.received + progress.sent,
                progress.to_receive + progress.to_send,
            )
        });
        let served = serving.map(|serving| percent(serving.sent, serving.to_send));
        let percent = running.max(served).unwrap_or(0);
        SyncState::Pairing { percent }
    };
    DeviceSyncViewModel {
        state,
        reachability,
        last_synced_at_ms: last_synced,
    }
}

fn percent(done: u64, total: u64) -> u8 {
    if total == 0 {
        return 0;
    }
    u8::try_from((done * 100 / total).min(100)).unwrap_or(100)
}

/// What went wrong with a sync that reached the device, for the user.
/// `None` when it worked or when the device could not be reached.
fn error_text(result: &Result<SyncReport, ReplicationError>) -> Option<String> {
    match result {
        Ok(report) if report.held.is_empty() && report.held_by_peer.is_empty() => None,
        // Held back: a clock is more than a day ahead (ADR 0001).
        Ok(_) => Some("A clock is ahead: check the dates".to_owned()),
        Err(ReplicationError::Network(NetworkError::Unreachable(_) | NetworkError::Timeout(_))) => {
            None
        }
        // It runs, but serves no library or another one.
        Err(
            ReplicationError::Network(NetworkError::NoHandler { .. })
            | ReplicationError::Remote(RemoteError::WrongLibrary { .. }),
        ) => Some("The library is not open there".to_owned()),
        Err(ReplicationError::Interrupted) => Some("The sync was interrupted".to_owned()),
        Err(error) => Some(error.to_string()),
    }
}

#[cfg(test)]
mod tests;
