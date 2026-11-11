use super::*;

fn files(tracks: u32, local: u32, downloading: u32) -> CollectionFiles {
    CollectionFiles {
        tracks,
        local,
        downloading,
        bytes: u64::from(tracks) * 10,
        local_bytes: u64::from(local) * 10,
    }
}

#[test]
fn a_header_offers_what_is_missing_then_follows_the_download() {
    assert_eq!(collection_state(&files(0, 0, 0)), CollectionState::Empty);
    assert_eq!(
        collection_state(&files(10, 4, 0)),
        CollectionState::Partial {
            local: 4,
            tracks: 10,
            to_download: 6,
            bytes: 60
        }
    );
    assert_eq!(
        collection_state(&files(10, 5, 3)),
        CollectionState::Downloading {
            downloading: 3,
            local: 5,
            tracks: 10,
            fraction: 0.5
        }
    );
    assert_eq!(
        collection_state(&files(10, 10, 0)),
        CollectionState::AllHere { bytes: 100 }
    );
}

#[test]
fn a_download_that_does_not_fit_is_refused() {
    let plan = |free| DownloadPlan {
        tracks: 2,
        bytes: 100,
        free_bytes: free,
    };
    assert!(fits(&plan(Some(100))));
    assert!(!fits(&plan(Some(99))));
    assert!(fits(&plan(None)));
}
