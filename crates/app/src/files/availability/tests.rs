use super::*;
use crate::SyncProgressViewModel;

#[test]
fn files_require_a_successful_sync_and_no_connection_problem() {
    let mut sync = DeviceSyncViewModel {
        progress: Some(SyncProgressViewModel::default()),
        ..Default::default()
    };
    assert!(!sync.can_provide_files());
    // A persisted last_synced_at_ms from a previous session does not make a peer reachable yet.
    sync.last_synced_at_ms = Some(1);
    assert!(!sync.can_provide_files());
    sync.reachable = true;
    assert!(sync.can_provide_files());
    sync.problem = Some(SyncProblem::ClockAhead);
    assert!(sync.can_provide_files());
    for problem in [
        SyncProblem::Unreachable,
        SyncProblem::Interrupted,
        SyncProblem::LibraryNotOpen,
        SyncProblem::Failed("sync failed".to_owned()),
    ] {
        sync.problem = Some(problem);
        assert!(!sync.can_provide_files());
    }
}

fn files(tracks: u32, local: u32, downloading: u32) -> CollectionFiles {
    CollectionFiles {
        tracks,
        local,
        downloading,
        pending: 0,
        bytes: u64::from(tracks) * 10,
        local_bytes: u64::from(local) * 10,
    }
}

#[test]
fn a_collection_offers_what_is_missing_then_follows_the_download() {
    assert_eq!(files(0, 0, 0).download_state(), CollectionState::Empty);
    assert!(!files(0, 0, 0).all_here());
    assert_eq!(
        files(10, 4, 0).download_state(),
        CollectionState::Partial {
            missing_tracks: 6,
            missing_bytes: 60,
        }
    );
    let pending = CollectionFiles {
        pending: 3,
        ..files(10, 4, 0)
    };
    assert_eq!(pending.download_state(), CollectionState::Pending);
    let mixed = CollectionFiles {
        pending: 2,
        ..files(10, 5, 1)
    };
    assert_eq!(mixed.download_state(), CollectionState::Downloading);
    assert_eq!(
        files(10, 5, 3).download_state(),
        CollectionState::Downloading
    );
    assert_eq!(files(10, 10, 0).download_state(), CollectionState::AllHere);
    assert!(files(10, 10, 0).all_here());
}

#[test]
fn an_active_download_takes_priority_even_when_all_files_are_here() {
    let files = files(10, 10, 1);
    assert_eq!(files.download_state(), CollectionState::Downloading);
    assert!(files.all_here());
}

#[test]
fn missing_bytes_saturate_if_the_total_is_smaller_than_the_local_size() {
    let files = CollectionFiles {
        bytes: 30,
        ..files(10, 4, 0)
    };
    assert_eq!(
        files.download_state(),
        CollectionState::Partial {
            missing_tracks: 6,
            missing_bytes: 0,
        }
    );
}
