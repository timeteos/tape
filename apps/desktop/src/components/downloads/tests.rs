use super::*;

#[test]
fn a_download_that_does_not_fit_is_refused() {
    let plan = |free| DownloadPlan {
        tracks: 2,
        bytes: 100,
        sources: Vec::new(),
        free_bytes: free,
    };
    assert!(fits(&plan(Some(100))));
    assert!(!fits(&plan(Some(99))));
    assert!(fits(&plan(None)));
}
