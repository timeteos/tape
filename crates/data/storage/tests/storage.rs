//! The device's files (ADR 0005, section 3).

use std::path::Path;

use tape_core::ops::BlobId;
use tape_storage::{ImageSize, ImportedSource, Status, Storage, StoredFile, is_file_of};

fn blob_of(bytes: &[u8]) -> BlobId {
    BlobId(*blake3::hash(bytes).as_bytes())
}

fn row(blob: BlobId, path: &Path, status: Status, size: u64) -> StoredFile {
    StoredFile {
        blob,
        path: path.to_owned(),
        status,
        size,
        image: None,
    }
}

#[tokio::test]
async fn rows_are_recorded_replaced_and_removed() {
    let storage = Storage::in_memory().await.unwrap();
    let a = BlobId([1; 32]);
    let b = BlobId([2; 32]);
    assert_eq!(storage.get(a).await.unwrap(), None);

    let first = row(a, Path::new("/music/a.flac"), Status::Present, 10);
    let second = row(b, Path::new("/music/b.mp3"), Status::Downloading, 20);
    storage
        .record(&[first.clone(), second.clone()])
        .await
        .unwrap();
    assert_eq!(storage.get(a).await.unwrap(), Some(first.clone()));
    let many = storage.get_many(&[a, b, a, BlobId([3; 32])]).await.unwrap();
    assert_eq!(many.len(), 2);
    assert_eq!(many[&b], second);
    assert_eq!(
        storage.with_status(Status::Downloading).await.unwrap(),
        vec![second]
    );

    // One row per blob: recording it again replaces it.
    let moved = row(a, Path::new("/elsewhere/a.flac"), Status::Present, 10);
    storage.record(std::slice::from_ref(&moved)).await.unwrap();
    assert_eq!(storage.get(a).await.unwrap(), Some(moved));

    storage.set_status(b, Status::Present).await.unwrap();
    storage.remove(b).await.unwrap();
    assert_eq!(storage.get(b).await.unwrap(), None);
}

#[tokio::test]
async fn a_present_file_that_disappeared_is_missing_until_it_comes_back_unchanged() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("song.flac");
    let bytes = b"the song".to_vec();
    std::fs::write(&path, &bytes).unwrap();
    let blob = blob_of(&bytes);
    let storage = Storage::in_memory().await.unwrap();
    storage
        .record(&[row(blob, &path, Status::Present, bytes.len() as u64)])
        .await
        .unwrap();
    assert_eq!(storage.locate(blob).await.unwrap(), Some(path.clone()));

    // Deleted behind the app's back: reported, not forgotten.
    std::fs::remove_file(&path).unwrap();
    assert_eq!(storage.locate(blob).await.unwrap(), None);
    let status = |storage: Storage| async move { storage.get(blob).await.unwrap().unwrap().status };
    assert_eq!(status(storage.clone()).await, Status::Missing);

    // Back, but changed: still missing.
    std::fs::write(&path, b"the song, edited").unwrap();
    assert_eq!(storage.locate(blob).await.unwrap(), None);
    assert_eq!(status(storage.clone()).await, Status::Missing);

    // Back as it was: present again.
    std::fs::write(&path, &bytes).unwrap();
    assert_eq!(storage.locate(blob).await.unwrap(), Some(path));
    assert_eq!(status(storage.clone()).await, Status::Present);
}

#[tokio::test]
async fn a_file_being_downloaded_is_not_located() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("partial.flac");
    std::fs::write(&path, b"half").unwrap();
    let storage = Storage::in_memory().await.unwrap();
    let blob = BlobId([7; 32]);
    storage
        .record(&[row(blob, &path, Status::Downloading, 8)])
        .await
        .unwrap();
    assert_eq!(storage.locate(blob).await.unwrap(), None);
    assert_eq!(storage.locate(BlobId([8; 32])).await.unwrap(), None);
}

#[tokio::test]
async fn a_file_is_checked_by_size_then_hash() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("file");
    std::fs::write(&path, b"abc").unwrap();
    let blob = blob_of(b"abc");
    assert!(is_file_of(&path, blob, 3).await);
    assert!(!is_file_of(&path, blob, 4).await);
    assert!(!is_file_of(&path, blob_of(b"abd"), 3).await);
    assert!(!is_file_of(&dir.path().join("none"), blob, 3).await);
    assert!(!is_file_of(dir.path(), blob, 3).await);
}

#[tokio::test]
async fn a_download_ends_only_if_its_row_still_says_downloading_there() {
    let storage = Storage::in_memory().await.unwrap();
    let blob = BlobId([9; 32]);
    let path = Path::new("/app/audio/x.flac");
    // No row: nothing to finish or abandon.
    assert!(!storage.finish_download(blob, path, None).await.unwrap());
    assert_eq!(storage.abandon_download(blob).await.unwrap(), None);

    storage
        .record(&[row(blob, path, Status::Downloading, 5)])
        .await
        .unwrap();
    assert!(
        !storage
            .finish_download(blob, Path::new("/elsewhere"), None)
            .await
            .unwrap()
    );
    assert!(storage.finish_download(blob, path, None).await.unwrap());
    assert_eq!(
        storage.get(blob).await.unwrap().unwrap().status,
        Status::Present
    );
    // Present: abandoning a download leaves it alone.
    assert_eq!(storage.abandon_download(blob).await.unwrap(), None);
    assert!(storage.get(blob).await.unwrap().is_some());

    storage
        .record(&[row(blob, path, Status::Downloading, 5)])
        .await
        .unwrap();
    assert_eq!(
        storage.abandon_download(blob).await.unwrap(),
        Some(path.to_owned())
    );
    assert_eq!(storage.get(blob).await.unwrap(), None);
}

#[tokio::test]
async fn a_status_changes_only_if_the_row_is_still_the_one_looked_at() {
    // A file found again is hashed; meanwhile the user imports it from
    // another folder.
    let storage = Storage::in_memory().await.unwrap();
    let blob = BlobId([5; 32]);
    let missing = row(blob, Path::new("/music/old.flac"), Status::Missing, 5);
    storage
        .record(std::slice::from_ref(&missing))
        .await
        .unwrap();
    let imported = row(blob, Path::new("/music/new.flac"), Status::Present, 5);
    storage
        .record(std::slice::from_ref(&imported))
        .await
        .unwrap();
    // The check of the old file must not take the row back.
    assert!(
        !storage
            .change_status(&missing, Status::Present)
            .await
            .unwrap()
    );
    assert_eq!(storage.get(blob).await.unwrap(), Some(imported));
}

#[tokio::test]
async fn batched_download_claims_and_finishes_keep_each_rows_condition() {
    let storage = Storage::in_memory().await.unwrap();
    let first = row(
        BlobId([4; 32]),
        Path::new("/app/one"),
        Status::Downloading,
        5,
    );
    let second = row(
        BlobId([5; 32]),
        Path::new("/app/two"),
        Status::Downloading,
        5,
    );
    assert_eq!(
        storage
            .claim_many(&[first.clone(), first.clone(), second.clone()])
            .await
            .unwrap(),
        vec![true, false, true],
    );
    assert_eq!(
        storage
            .finish_downloads(&[
                (first.blob, &second.path, None),
                (second.blob, &second.path, None),
                (second.blob, &second.path, None),
            ])
            .await
            .unwrap(),
        vec![false, true, false],
    );
    assert_eq!(storage.get(first.blob).await.unwrap(), Some(first));
    assert_eq!(
        storage.get(second.blob).await.unwrap().unwrap().status,
        Status::Present
    );
}

#[tokio::test]
async fn an_images_size_is_stored_with_the_file_and_survives_status_changes() {
    let storage = Storage::in_memory().await.unwrap();
    let blob = BlobId([4; 32]);
    let path = Path::new("/app/artwork/x.jpg");
    let size = ImageSize {
        width: 1200,
        height: 800,
    };
    storage
        .record(&[row(blob, path, Status::Downloading, 5)])
        .await
        .unwrap();
    assert_eq!(storage.get(blob).await.unwrap().unwrap().image, None);
    assert!(
        storage
            .finish_download(blob, path, Some(size))
            .await
            .unwrap()
    );
    assert_eq!(storage.get(blob).await.unwrap().unwrap().image, Some(size));
    storage.set_status(blob, Status::Missing).await.unwrap();
    assert_eq!(storage.get(blob).await.unwrap().unwrap().image, Some(size));
    assert_eq!(
        storage.get_many(&[blob]).await.unwrap()[&blob].image,
        Some(size)
    );
}

#[tokio::test]
async fn a_download_is_claimed_only_for_a_file_never_seen() {
    let storage = Storage::in_memory().await.unwrap();
    let blob = BlobId([6; 32]);
    let download = row(blob, Path::new("/app/audio/x.flac"), Status::Downloading, 5);
    // Never seen: claimed.
    assert!(
        storage
            .claim_many(std::slice::from_ref(&download))
            .await
            .unwrap()[0]
    );
    // Downloading already: not again.
    assert!(
        !storage
            .claim_many(std::slice::from_ref(&download))
            .await
            .unwrap()[0]
    );
    // Imported meanwhile: the imported file stays.
    let imported = row(blob, Path::new("/music/x.flac"), Status::Present, 5);
    storage
        .record(std::slice::from_ref(&imported))
        .await
        .unwrap();
    assert!(
        !storage
            .claim_many(std::slice::from_ref(&download))
            .await
            .unwrap()[0]
    );
    assert_eq!(storage.get(blob).await.unwrap(), Some(imported.clone()));
    // Gone from the disk (missing): not claimed either. The user is told,
    // nothing replaces it by itself.
    storage.set_status(blob, Status::Missing).await.unwrap();
    assert!(
        !storage
            .claim_many(std::slice::from_ref(&download))
            .await
            .unwrap()[0]
    );
    assert_eq!(
        storage.get(blob).await.unwrap(),
        Some(StoredFile {
            status: Status::Missing,
            ..imported
        })
    );
}

#[tokio::test]
async fn an_import_takes_a_row_never_seen_or_missing_but_not_another() {
    let storage = Storage::in_memory().await.unwrap();
    let blob = BlobId([7; 32]);
    let copy = row(blob, Path::new("/app/audio/x.flac"), Status::Downloading, 5);
    // Never seen: taken.
    assert!(storage.claim_for_import(&copy).await.unwrap());
    // Being written (by a download or another import): not taken.
    assert!(!storage.claim_for_import(&copy).await.unwrap());
    // Present: not taken.
    storage.set_status(blob, Status::Present).await.unwrap();
    assert!(!storage.claim_for_import(&copy).await.unwrap());
    // Missing: the user imports the file again, the copy takes its place.
    let lost = row(blob, Path::new("/app/audio/old.flac"), Status::Missing, 5);
    storage.record(std::slice::from_ref(&lost)).await.unwrap();
    assert!(storage.claim_for_import(&copy).await.unwrap());
    assert_eq!(storage.get(blob).await.unwrap(), Some(copy));
}

#[tokio::test]
async fn imported_sources_are_remembered_by_path() {
    let storage = Storage::in_memory().await.unwrap();
    let source = |path: &str, modified: i64, blob: u8| ImportedSource {
        path: path.into(),
        size: 10,
        modified,
        blob: BlobId([blob; 32]),
    };
    let a = source("/music/a.flac", 1, 1);
    let b = source("/music/b.flac", 2, 2);
    storage
        .record_imported_sources(&[a.clone(), b.clone()])
        .await
        .unwrap();
    let found = storage
        .imported_sources(&[a.path.clone(), "/music/c.flac".into()])
        .await
        .unwrap();
    assert_eq!(found.len(), 1);
    assert_eq!(found[&a.path], a);

    // Imported again after a change: replaced.
    let changed = source("/music/a.flac", 3, 3);
    storage
        .record_imported_sources(std::slice::from_ref(&changed))
        .await
        .unwrap();
    let found = storage
        .imported_sources(&[a.path.clone(), b.path.clone()])
        .await
        .unwrap();
    assert_eq!(found[&a.path], changed);
    assert_eq!(found[&b.path], b);
}

#[tokio::test]
async fn paths_inside_the_root_are_stored_relative_and_the_others_are_not() {
    let dir = tempfile::tempdir().unwrap();
    let files_root = dir.path().join("files");
    let path = dir.path().join("device.db");
    let storage = Storage::open(&path, &files_root).await.unwrap();
    let inside = BlobId([1; 32]);
    let outside = BlobId([2; 32]);
    let new_path = files_root.join("audio/new");
    let outside_path = Path::new("/music/out");
    storage
        .record(&[
            row(inside, &new_path, Status::Downloading, 1),
            row(outside, outside_path, Status::Present, 1),
        ])
        .await
        .unwrap();
    assert!(
        storage
            .finish_download(inside, &new_path, None)
            .await
            .unwrap()
    );

    let database = turso::Builder::new_local(path.to_str().unwrap())
        .build()
        .await
        .unwrap();
    let connection = database.connect().unwrap();
    for (blob, expected) in [(inside, "audio/new"), (outside, "/music/out")] {
        let mut rows = connection
            .query(
                "SELECT path FROM storage WHERE blob_id = ?1",
                turso::params![blob.0.to_vec()],
            )
            .await
            .unwrap();
        assert_eq!(
            rows.next()
                .await
                .unwrap()
                .unwrap()
                .get::<String>(0)
                .unwrap(),
            expected
        );
    }
    assert_eq!(storage.get(inside).await.unwrap().unwrap().path, new_path);
    assert_eq!(
        storage.get(outside).await.unwrap().unwrap().path,
        outside_path
    );
}

#[tokio::test]
async fn a_database_from_an_older_build_is_rejected() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("device.db");
    let database = turso::Builder::new_local(path.to_str().unwrap())
        .build()
        .await
        .unwrap();
    let connection = database.connect().unwrap();
    connection
        .execute(
            "CREATE TABLE config_store_meta (key TEXT PRIMARY KEY, value TEXT NOT NULL)",
            (),
        )
        .await
        .unwrap();
    let error = Storage::open(&path, &dir.path().join("files"))
        .await
        .err()
        .unwrap();
    assert!(
        error
            .to_string()
            .contains("unsupported database schema version")
    );
    let mut tables = connection
        .query("SELECT name FROM sqlite_schema WHERE type = 'table'", ())
        .await
        .unwrap();
    assert_eq!(
        tables
            .next()
            .await
            .unwrap()
            .unwrap()
            .get::<String>(0)
            .unwrap(),
        "config_store_meta"
    );
    assert!(tables.next().await.unwrap().is_none());
}
