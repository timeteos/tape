//! The device's files (ADR 0005, section 3).

use std::path::Path;

use tape_core::ops::BlobId;
use tape_storage::{Origin, Status, Storage, StoredFile, is_file_of};

fn blob_of(bytes: &[u8]) -> BlobId {
    BlobId(*blake3::hash(bytes).as_bytes())
}

fn row(blob: BlobId, path: &Path, status: Status, size: u64) -> StoredFile {
    StoredFile {
        blob,
        path: path.to_owned(),
        status,
        origin: Origin::App,
        size,
    }
}

#[tokio::test]
async fn rows_are_recorded_replaced_and_removed() {
    let storage = Storage::in_memory().await.unwrap();
    let a = BlobId([1; 32]);
    let b = BlobId([2; 32]);
    assert_eq!(storage.get(a).await.unwrap(), None);

    let first = row(a, Path::new("/music/a.flac"), Status::Present, 10);
    let second = StoredFile {
        origin: Origin::User,
        ..row(b, Path::new("/music/b.mp3"), Status::Downloading, 20)
    };
    storage
        .record(&[first.clone(), second.clone()])
        .await
        .unwrap();
    assert_eq!(storage.get(a).await.unwrap(), Some(first.clone()));
    let many = storage.get_many(&[a, b, BlobId([3; 32])]).await.unwrap();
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
    assert_eq!(storage.present_bytes().await.unwrap(), (20, 10));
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
    assert!(!storage.finish_download(blob, path).await.unwrap());
    assert_eq!(storage.abandon_download(blob).await.unwrap(), None);

    storage
        .record(&[row(blob, path, Status::Downloading, 5)])
        .await
        .unwrap();
    assert!(
        !storage
            .finish_download(blob, Path::new("/elsewhere"))
            .await
            .unwrap()
    );
    assert!(storage.finish_download(blob, path).await.unwrap());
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
    let imported = StoredFile {
        origin: Origin::User,
        ..row(blob, Path::new("/music/new.flac"), Status::Present, 5)
    };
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
async fn a_download_is_claimed_only_for_a_file_never_seen() {
    let storage = Storage::in_memory().await.unwrap();
    let blob = BlobId([6; 32]);
    let download = row(blob, Path::new("/app/audio/x.flac"), Status::Downloading, 5);
    // Never seen: claimed.
    assert!(storage.claim(&download).await.unwrap());
    // Downloading already: not again.
    assert!(!storage.claim(&download).await.unwrap());
    // Imported meanwhile: the user's file stays.
    let imported = StoredFile {
        origin: Origin::User,
        ..row(blob, Path::new("/music/x.flac"), Status::Present, 5)
    };
    storage
        .record(std::slice::from_ref(&imported))
        .await
        .unwrap();
    assert!(!storage.claim(&download).await.unwrap());
    assert_eq!(storage.get(blob).await.unwrap(), Some(imported.clone()));
    // Gone from the disk (missing): not claimed either. The user is told,
    // nothing replaces it by itself.
    storage.set_status(blob, Status::Missing).await.unwrap();
    assert!(!storage.claim(&download).await.unwrap());
    assert_eq!(
        storage.get(blob).await.unwrap(),
        Some(StoredFile {
            status: Status::Missing,
            ..imported
        })
    );
}
