//! Which files this device has: the `storage` table of the device database,
//! shared by all the libraries of the device (ADR 0003; the table and its
//! states are in ADR 0005, section 3).
//!
//! One row per blob, found or written on this device:
//!
//! - [`Status::Present`]: the file is at `path`, checked;
//! - [`Status::Downloading`]: a download writes it at `path`, not to be read;
//! - [`Status::Missing`]: it was here and is not any more. The app is not
//!   alone on the disk: a file deleted or a disk unplugged is reported, not
//!   forgotten, and nothing is done about it by itself (no download).
//!
//! Every file is in the app's own folders: downloads, the copies made at
//! import, covers (ADR 0006).
//!
//! The data root is the folder of the device database. A path inside it is
//! stored relative to it, so that the data folder can move (iOS moves it
//! when the app is installed over itself); any other path is stored
//! absolute. Callers only see absolute paths. Rows written absolute inside
//! the root are made relative when the storage is opened.
//!
//! The device database also remembers the sources imported on this device
//! ([`ImportedSource`]), so that importing a folder again skips the files
//! already imported without opening them.
//!
//! The storage does what it is told; deciding what to download or delete is
//! the app's job. The one thing it does on its own is keep `Present` and
//! `Missing` true when it looks a file up ([`Storage::locate`]).

use std::collections::HashMap;
use std::fmt;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use tape_core::ops::BlobId;
use tokio::sync::Mutex;
use turso::{Connection, params};

/// The device database's connection, shared by the storage and the app's
/// config store.
///
/// A Turso connection serves one task at a time: two statements stepping at
/// once get "concurrent use forbidden", a statement run during another task's
/// transaction joins it, and a second `BEGIN` fails. So the connection is
/// behind a lock, taken for every read and write, for as long as the rows or
/// the transaction last.
pub type SharedConnection = Arc<Mutex<Connection>>;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Status {
    Present,
    Downloading,
    Missing,
}

impl Status {
    fn as_str(self) -> &'static str {
        match self {
            Self::Present => "present",
            Self::Downloading => "downloading",
            Self::Missing => "missing",
        }
    }

    fn parse(text: &str) -> Result<Self, StorageError> {
        match text {
            "present" => Ok(Self::Present),
            "downloading" => Ok(Self::Downloading),
            "missing" => Ok(Self::Missing),
            other => Err(StorageError(format!("unknown status {other:?}"))),
        }
    }
}

/// A row of the table.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoredFile {
    pub blob: BlobId,
    pub path: PathBuf,
    pub status: Status,
    pub size: u64,
}

/// A file imported on this device: where it was, as it was then, and the
/// blob of its copy.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImportedSource {
    pub path: PathBuf,
    pub size: u64,
    /// Its modification time, in nanoseconds since 1970.
    pub modified: i64,
    pub blob: BlobId,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StorageError(pub String);

impl fmt::Display for StorageError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "storage: {}", self.0)
    }
}

impl std::error::Error for StorageError {}

impl From<turso::Error> for StorageError {
    fn from(error: turso::Error) -> Self {
        Self(error.to_string())
    }
}

pub type StorageResult<T> = Result<T, StorageError>;

const SCHEMA: &str = r#"
CREATE TABLE IF NOT EXISTS storage (
    blob_id TEXT PRIMARY KEY,
    path    TEXT NOT NULL,
    status  TEXT NOT NULL,
    size    INTEGER NOT NULL
);
CREATE INDEX IF NOT EXISTS storage_path ON storage (path);
CREATE TABLE IF NOT EXISTS imported_sources (
    path     TEXT PRIMARY KEY,
    size     INTEGER NOT NULL,
    modified INTEGER NOT NULL,
    blob_id  TEXT NOT NULL
);
"#;

/// Rows looked up per query, below SQLite's limit on parameters.
const CHUNK: usize = 500;

/// The device's files. Cheap to clone: one connection, shared.
#[derive(Clone)]
pub struct Storage {
    connection: SharedConnection,
    /// The data root: the folder of the device database.
    root: PathBuf,
}

impl Storage {
    /// On the device database's connection, whose folder is `root`; makes
    /// the table if needed, and stores relative the absolute paths of rows
    /// that are inside `root` (made before paths were relative).
    pub async fn new(connection: SharedConnection, root: PathBuf) -> StorageResult<Self> {
        {
            let connection = connection.lock().await;
            connection.execute_batch(SCHEMA).await?;
            if let Some(root) = root.to_str().filter(|root| !root.is_empty()) {
                connection
                    .execute(
                        "UPDATE storage SET path = substr(path, ?2 + 2) \
                         WHERE substr(path, 1, ?2 + 1) = ?1 || '/'",
                        params![root, root.chars().count() as i64],
                    )
                    .await?;
            }
        }
        Ok(Self { connection, root })
    }

    /// A storage of its own, in memory (tests).
    pub async fn in_memory() -> StorageResult<Self> {
        let database = turso::Builder::new_local(":memory:").build().await?;
        Self::new(
            Arc::new(Mutex::new(database.connect()?)),
            PathBuf::from("/data-root"),
        )
        .await
    }

    pub async fn get(&self, blob: BlobId) -> StorageResult<Option<StoredFile>> {
        Ok(self.get_many(&[blob]).await?.remove(&blob))
    }

    /// The rows of these blobs, for those that have one.
    pub async fn get_many(&self, blobs: &[BlobId]) -> StorageResult<HashMap<BlobId, StoredFile>> {
        let mut found = HashMap::new();
        let connection = self.connection.lock().await;
        for chunk in blobs.chunks(CHUNK) {
            let placeholders = vec!["?"; chunk.len()].join(", ");
            let sql = format!(
                "SELECT blob_id, path, status, size FROM storage \
                 WHERE blob_id IN ({placeholders})"
            );
            let ids: Vec<String> = chunk.iter().map(|blob| blob.to_text()).collect();
            let mut rows = connection.query(&sql, turso::params_from_iter(ids)).await?;
            while let Some(row) = rows.next().await? {
                let file = read_row(&self.root, &row)?;
                found.insert(file.blob, file);
            }
        }
        Ok(found)
    }

    /// The rows that say a file is here at one of these paths.
    pub async fn present_at(&self, paths: &[PathBuf]) -> StorageResult<Vec<StoredFile>> {
        let mut found = Vec::new();
        let connection = self.connection.lock().await;
        for chunk in paths.chunks(CHUNK) {
            let placeholders = vec!["?"; chunk.len()].join(", ");
            let sql = format!(
                "SELECT blob_id, path, status, size FROM storage \
                 WHERE status = '{}' AND path IN ({placeholders})",
                Status::Present.as_str()
            );
            let texts = (chunk.iter())
                .map(|path| stored_text(&self.root, path))
                .collect::<StorageResult<Vec<_>>>()?;
            let mut rows = connection
                .query(&sql, turso::params_from_iter(texts))
                .await?;
            while let Some(row) = rows.next().await? {
                found.push(read_row(&self.root, &row)?);
            }
        }
        Ok(found)
    }

    /// Every row with this status.
    pub async fn with_status(&self, status: Status) -> StorageResult<Vec<StoredFile>> {
        let connection = self.connection.lock().await;
        let mut rows = connection
            .query(
                "SELECT blob_id, path, status, size FROM storage WHERE status = ?1 \
                 ORDER BY blob_id",
                [status.as_str()],
            )
            .await?;
        let mut files = Vec::new();
        while let Some(row) = rows.next().await? {
            files.push(read_row(&self.root, &row)?);
        }
        Ok(files)
    }

    /// Write these rows, replacing those of the same blobs, in one
    /// transaction.
    pub async fn record(&self, files: &[StoredFile]) -> StorageResult<()> {
        if files.is_empty() {
            return Ok(());
        }
        let connection = self.connection.lock().await;
        let tx = connection.unchecked_transaction().await?;
        for file in files {
            tx.execute(
                r#"INSERT INTO storage (blob_id, path, status, size)
                   VALUES (?1, ?2, ?3, ?4)
                   ON CONFLICT (blob_id) DO UPDATE SET
                       path = excluded.path, status = excluded.status,
                       size = excluded.size"#,
                params![
                    file.blob.to_text(),
                    stored_text(&self.root, &file.path)?,
                    file.status.as_str(),
                    size_sql(file.size)?
                ],
            )
            .await?;
        }
        tx.commit().await?;
        Ok(())
    }

    /// Change the status of a blob's row, if it has one.
    pub async fn set_status(&self, blob: BlobId, status: Status) -> StorageResult<()> {
        self.connection
            .lock()
            .await
            .execute(
                "UPDATE storage SET status = ?1 WHERE blob_id = ?2",
                params![status.as_str(), blob.to_text()],
            )
            .await?;
        Ok(())
    }

    /// A download ended well: the row becomes `Present`, if it still says
    /// `Downloading` at `path` (nothing else replaced it meanwhile).
    /// Returns whether it did.
    pub async fn finish_download(&self, blob: BlobId, path: &Path) -> StorageResult<bool> {
        let connection = self.connection.lock().await;
        let changed = connection
            .execute(
                "UPDATE storage SET status = 'present' \
                 WHERE blob_id = ?1 AND status = 'downloading' AND path = ?2",
                params![blob.to_text(), stored_text(&self.root, path)?],
            )
            .await?;
        Ok(changed > 0)
    }

    /// A download will not end well: its row goes, if it still says
    /// `Downloading`. Returns the path of the file to delete.
    pub async fn abandon_download(&self, blob: BlobId) -> StorageResult<Option<PathBuf>> {
        let connection = self.connection.lock().await;
        let tx = connection.unchecked_transaction().await?;
        let mut rows = tx
            .query(
                "SELECT path FROM storage WHERE blob_id = ?1 AND status = 'downloading'",
                [blob.to_text()],
            )
            .await?;
        let path = match rows.next().await? {
            Some(row) => Some(self.root.join(row.get::<String>(0)?)),
            None => None,
        };
        drop(rows);
        if path.is_some() {
            tx.execute(
                "DELETE FROM storage WHERE blob_id = ?1 AND status = 'downloading'",
                [blob.to_text()],
            )
            .await?;
        }
        tx.commit().await?;
        Ok(path)
    }

    /// Forget a blob: no row means the device never saw its file. The file
    /// itself is the caller's business.
    pub async fn remove(&self, blob: BlobId) -> StorageResult<()> {
        self.connection
            .lock()
            .await
            .execute("DELETE FROM storage WHERE blob_id = ?1", [blob.to_text()])
            .await?;
        Ok(())
    }

    /// Forget a blob whose file went missing, so that it can be downloaded
    /// again (the user asked for it: ADR 0005, section 3). Returns whether
    /// the row said `Missing`; any other row stays.
    pub async fn forget_missing(&self, blob: BlobId) -> StorageResult<bool> {
        let changed = self
            .connection
            .lock()
            .await
            .execute(
                "DELETE FROM storage WHERE blob_id = ?1 AND status = 'missing'",
                [blob.to_text()],
            )
            .await?;
        Ok(changed > 0)
    }

    /// Forget these blobs, in one transaction.
    pub async fn remove_many(&self, blobs: &[BlobId]) -> StorageResult<()> {
        if blobs.is_empty() {
            return Ok(());
        }
        let connection = self.connection.lock().await;
        let tx = connection.unchecked_transaction().await?;
        for blob in blobs {
            tx.execute("DELETE FROM storage WHERE blob_id = ?1", [blob.to_text()])
                .await?;
        }
        tx.commit().await?;
        Ok(())
    }

    /// Where the file of `blob` is, if this device has it: its row says
    /// `Present` and the file is there. Keeps the row true on the way:
    ///
    /// - a `Present` file that is not there any more becomes `Missing`;
    /// - a `Missing` file found again at its place is hashed, and becomes
    ///   `Present` if it is still the same file (the app does not trust a
    ///   file it lost sight of).
    pub async fn locate(&self, blob: BlobId) -> StorageResult<Option<PathBuf>> {
        let Some(file) = self.get(blob).await? else {
            return Ok(None);
        };
        match file.status {
            Status::Downloading => Ok(None),
            Status::Present => {
                if tokio::fs::try_exists(&file.path).await.unwrap_or(false) {
                    Ok(Some(file.path))
                } else {
                    self.change_status(&file, Status::Missing).await?;
                    Ok(None)
                }
            }
            Status::Missing => {
                // Only if the row is still the one checked: an import may
                // have replaced it meanwhile.
                if is_file_of(&file.path, blob, file.size).await
                    && self.change_status(&file, Status::Present).await?
                {
                    Ok(Some(file.path))
                } else {
                    Ok(None)
                }
            }
        }
    }

    /// Change the status of `file`'s row only if it is still as `file`
    /// says (same status, same path). Returns whether it was.
    pub async fn change_status(&self, file: &StoredFile, status: Status) -> StorageResult<bool> {
        let connection = self.connection.lock().await;
        let changed = connection
            .execute(
                "UPDATE storage SET status = ?1 WHERE blob_id = ?2 AND status = ?3 AND path = ?4",
                params![
                    status.as_str(),
                    file.blob.to_text(),
                    file.status.as_str(),
                    stored_text(&self.root, &file.path)?
                ],
            )
            .await?;
        Ok(changed > 0)
    }

    /// Record `file` if the device has no row for the blob, to start a
    /// download. Returns whether it did. A `Missing` row is not taken
    /// either: a missing file is the user's to deal with, no download
    /// replaces it by itself.
    pub async fn claim(&self, file: &StoredFile) -> StorageResult<bool> {
        let connection = self.connection.lock().await;
        let changed = connection
            .execute(
                r#"INSERT INTO storage (blob_id, path, status, size)
                   VALUES (?1, ?2, ?3, ?4)
                   ON CONFLICT (blob_id) DO NOTHING"#,
                params![
                    file.blob.to_text(),
                    stored_text(&self.root, &file.path)?,
                    file.status.as_str(),
                    size_sql(file.size)?
                ],
            )
            .await?;
        Ok(changed > 0)
    }

    /// Record `file` for an import that puts its file in place: if the
    /// device has no row for the blob, or a `Missing` one (the user
    /// imported the file again: ADR 0005, section 3). Returns whether it
    /// did; a `Present` or `Downloading` row stays as it is.
    pub async fn claim_for_import(&self, file: &StoredFile) -> StorageResult<bool> {
        let connection = self.connection.lock().await;
        let changed = connection
            .execute(
                r#"INSERT INTO storage (blob_id, path, status, size)
                   VALUES (?1, ?2, ?3, ?4)
                   ON CONFLICT (blob_id) DO UPDATE SET
                       path = excluded.path, status = excluded.status,
                       size = excluded.size
                   WHERE storage.status = 'missing'"#,
                params![
                    file.blob.to_text(),
                    stored_text(&self.root, &file.path)?,
                    file.status.as_str(),
                    size_sql(file.size)?
                ],
            )
            .await?;
        Ok(changed > 0)
    }

    /// What this device remembers of these sources, for those it imported.
    pub async fn imported_sources(
        &self,
        paths: &[PathBuf],
    ) -> StorageResult<HashMap<PathBuf, ImportedSource>> {
        let mut found = HashMap::new();
        let connection = self.connection.lock().await;
        for chunk in paths.chunks(CHUNK) {
            let placeholders = vec!["?"; chunk.len()].join(", ");
            let sql = format!(
                "SELECT path, size, modified, blob_id FROM imported_sources \
                 WHERE path IN ({placeholders})"
            );
            let texts = chunk
                .iter()
                .map(|path| path_text(path).map(str::to_owned))
                .collect::<StorageResult<Vec<String>>>()?;
            let mut rows = connection
                .query(&sql, turso::params_from_iter(texts))
                .await?;
            while let Some(row) = rows.next().await? {
                let blob: String = row.get(3)?;
                let source = ImportedSource {
                    path: PathBuf::from(row.get::<String>(0)?),
                    size: row.get::<i64>(1)?.max(0) as u64,
                    modified: row.get::<i64>(2)?,
                    blob: BlobId::parse_text(&blob)
                        .map_err(|_| StorageError(format!("bad blob id {blob}")))?,
                };
                found.insert(source.path.clone(), source);
            }
        }
        Ok(found)
    }

    /// Remember these sources as imported, replacing what was remembered of
    /// the same paths, in one transaction.
    pub async fn record_imported_sources(&self, sources: &[ImportedSource]) -> StorageResult<()> {
        if sources.is_empty() {
            return Ok(());
        }
        let connection = self.connection.lock().await;
        let tx = connection.unchecked_transaction().await?;
        for source in sources {
            tx.execute(
                r#"INSERT INTO imported_sources (path, size, modified, blob_id)
                   VALUES (?1, ?2, ?3, ?4)
                   ON CONFLICT (path) DO UPDATE SET
                       size = excluded.size, modified = excluded.modified,
                       blob_id = excluded.blob_id"#,
                params![
                    path_text(&source.path)?,
                    size_sql(source.size)?,
                    source.modified,
                    source.blob.to_text()
                ],
            )
            .await?;
        }
        tx.commit().await?;
        Ok(())
    }
}

/// Whether the file at `path` has `size` bytes and hashes to `blob`. Read
/// on a blocking thread.
pub async fn is_file_of(path: &Path, blob: BlobId, size: u64) -> bool {
    let path = path.to_owned();
    tokio::task::spawn_blocking(move || blob.is_content_of(&path, size))
        .await
        .unwrap_or(false)
}

fn read_row(root: &Path, row: &turso::Row) -> StorageResult<StoredFile> {
    let blob: String = row.get(0)?;
    Ok(StoredFile {
        blob: BlobId::parse_text(&blob).map_err(|_| StorageError(format!("bad blob id {blob}")))?,
        path: root.join(row.get::<String>(1)?),
        status: Status::parse(&row.get::<String>(2)?)?,
        size: row.get::<i64>(3)?.max(0) as u64,
    })
}

/// What is stored of `path`: relative to `root` if it is inside, as is
/// otherwise. A stored text is read back with `root.join(text)`, which
/// keeps an absolute text as it is.
pub fn stored_text(root: &Path, path: &Path) -> StorageResult<String> {
    path_text(path.strip_prefix(root).unwrap_or(path)).map(str::to_owned)
}

fn path_text(path: &Path) -> StorageResult<&str> {
    path.to_str()
        .ok_or_else(|| StorageError(format!("not a UTF-8 path: {}", path.display())))
}

fn size_sql(size: u64) -> StorageResult<i64> {
    i64::try_from(size).map_err(|_| StorageError(format!("size out of range: {size}")))
}
