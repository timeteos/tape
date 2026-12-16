use super::*;

#[test]
fn a_run_that_did_not_quit_leaves_its_marker_for_the_next() {
    let dir = tempfile::tempdir().unwrap();
    let marker = dir.path().join("new-device").join(RUN_MARKER);
    // The first run, and a run after a normal quit, find no marker.
    assert!(begin_run(&marker));
    std::fs::remove_file(&marker).unwrap();
    assert!(begin_run(&marker));
    // A run that crashed left it.
    assert!(!begin_run(&marker));
}
