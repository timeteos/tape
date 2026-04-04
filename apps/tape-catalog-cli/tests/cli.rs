use std::path::{Path, PathBuf};

use assert_cmd::Command;
use predicates::str::contains;
use tempfile::tempdir;

fn workspace_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .parent()
        .unwrap()
        .to_path_buf()
}

fn run_cli(db: &Path, args: &[&str]) -> Command {
    let mut command = Command::cargo_bin("tape-catalog-cli").unwrap();
    command.arg("--db").arg(db).args(args);
    command
}

#[test]
fn import_and_search_work_across_invocations() {
    let directory = tempdir().unwrap();
    let db = directory.path().join("catalog.db");
    let source = workspace_root().join("testdata/simple_track/Hyper-Ballad.flac");

    run_cli(&db, &["import", source.to_str().unwrap()])
        .assert()
        .success()
        .stdout(contains("imported tracks: 1"))
        .stdout(contains("Hyper-Ballad.flac -> imported"));

    run_cli(&db, &["search", "Björk"])
        .assert()
        .success()
        .stdout(contains("Hyper-Ballad"))
        .stdout(contains("Björk"))
        .stdout(contains("Post"));

    run_cli(&db, &["show", "ops"])
        .assert()
        .success()
        .stdout(contains("register_track"));

    run_cli(&db, &["sync", "status"])
        .assert()
        .success()
        .stdout(contains("no peer replication state recorded"));
}

#[test]
fn tag_commands_persist_changes() {
    let directory = tempdir().unwrap();
    let db = directory.path().join("catalog.db");
    let source = workspace_root().join("testdata/simple_track/Pale Blue - Dive.mp3");

    let import_output = run_cli(&db, &["import", source.to_str().unwrap()])
        .assert()
        .success()
        .get_output()
        .stdout
        .clone();
    let import_output = String::from_utf8(import_output).unwrap();
    let track_id = import_output
        .lines()
        .find(|line| line.contains(" -> imported"))
        .and_then(|line| line.split(" | ").next())
        .and_then(|line| line.split_whitespace().next())
        .unwrap()
        .to_owned();

    run_cli(
        &db,
        &["tag", "add", &track_id, "tag-favorite", "--name", "favorite"],
    )
    .assert()
    .success()
    .stdout(contains("tag added"));

    run_cli(&db, &["tag", "rename", "tag-favorite", "loved"])
        .assert()
        .success()
        .stdout(contains("tag renamed"));

    run_cli(&db, &["show", "track", &track_id])
        .assert()
        .success()
        .stdout(contains("title: Dive"))
        .stdout(contains("tags: loved"));

    run_cli(&db, &["tag", "remove", &track_id, "tag-favorite"])
        .assert()
        .success()
        .stdout(contains("tag removed"));

    run_cli(&db, &["show", "track", &track_id])
        .assert()
        .success()
        .stdout(contains("tags: -"));
}
