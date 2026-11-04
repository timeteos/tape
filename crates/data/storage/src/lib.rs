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
//!   forgotten.
//!
//! [`Origin`] says whose file it is: the user's (imported in place, never
//! deleted or moved by the app) or the app's (in its own folders).
//!
//! The storage does what it is told; deciding what to download or delete is
//! the app's job. The one thing it does on its own is keep `Present` and
//! `Missing` true when it looks a file up ([`Storage::locate`]).

use std::collections::HashMap;
use std::fmt;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use libsql::{Connection, params};
use tape_core::ops::BlobId;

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

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Origin {
    /// Imported from the user's folders: the app never deletes or moves it.
    User,
    /// In the app's folders (downloads, covers extracted at import): the
    /// app may delete it.
    App,
}

impl Origin {
    fn as_str(self) -> &'static str {
        match self {
            Self::User => "user",
            Self::App => "app",
        }
    }

    fn parse(text: &str) -> Result<Self, StorageError> {
        match text {
            "user" => Ok(Self::User),
            "app" => Ok(Self::App),
            other => Err(StorageError(format!("unknown origin {other:?}"))),
        }
    }
}

/// A row of the table.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoredFile {
    pub blob: BlobId,
    pub path: PathBuf,
    pub status: Status,
    pub origin: Origin,
    pub size: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StorageError(pub String);

impl fmt::Display for StorageError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "storage: {}", self.0)
    }
}

impl std::error::Error for StorageError {}

impl From<libsql::Error> for StorageError {
    fn from(error: libsql::Error) -> Self {
        Self(error.to_string())
    }
}

pub type StorageResult<T> = Result<T, StorageError>;

const SCHEMA: &str = r#"
CREATE TABLE IF NOT EXISTS storage (
    blob_id TEXT PRIMARY KEY,
    path    TEXT NOT NULL,
    status  TEXT NOT NULL,
    origin  TEXT NOT NULL,
    size    INTEGER NOT NULL
)
"#;

/// Rows looked up per query, below SQLite's limit on parameters.
const CHUNK: usize = 500;

/// The device's files. Cheap to clone: one connection, shared.
#[derive(Clone)]
pub struct Storage {
    connection: Arc<Connection>,
}

impl Storage {
    /// On the device database's connection; makes the table if needed.
    pub async fn new(connection: Arc<Connection>) -> StorageResult<Self> {
        connection.execute(SCHEMA, ()).await?;
        Ok(Self { connection })
    }

    /// A storage of its own, in memory (tests).
    pub async fn in_memory() -> StorageResult<Self> {
        let database = libsql::Builder::new_local(":memory:").build().await?;
        Self::new(Arc::new(database.connect()?)).await
    }

    pub async fn get(&self, blob: BlobId) -> StorageResult<Option<StoredFile>> {
        Ok(self.get_many(&[blob]).await?.remove(&blob))
    }

    /// The rows of these blobs, for those that have one.
    pub async fn get_many(&self, blobs: &[BlobId]) -> StorageResult<HashMap<BlobId, StoredFile>> {
        let mut found = HashMap::new();
        for chunk in blobs.chunks(CHUNK) {
            let placeholders = vec!["?"; chunk.len()].join(", ");
            let sql = format!(
                "SELECT blob_id, path, status, origin, size FROM storage \
                 WHERE blob_id IN ({placeholders})"
            );
            let ids: Vec<String> = chunk.iter().map(|blob| blob.to_text()).collect();
            let mut rows = self
                .connection
                .query(&sql, libsql::params_from_iter(ids))
                .await?;
            while let Some(row) = rows.next().await? {
                let file = read_row(&row)?;
                found.insert(file.blob, file);
            }
        }
        Ok(found)
    }

    /// Every row with this status.
    pub async fn with_status(&self, status: Status) -> StorageResult<Vec<StoredFile>> {
        let mut rows = self
            .connection
            .query(
                "SELECT blob_id, path, status, origin, size FROM storage WHERE status = ?1 \
                 ORDER BY blob_id",
                [status.as_str()],
            )
            .await?;
        let mut files = Vec::new();
        while let Some(row) = rows.next().await? {
            files.push(read_row(&row)?);
        }
        Ok(files)
    }

    /// Write these rows, replacing those of the same blobs, in one
    /// transaction.
    pub async fn record(&self, files: &[StoredFile]) -> StorageResult<()> {
        if files.is_empty() {
            return Ok(());
        }
        let tx = self.connection.transaction().await?;
        for file in files {
            tx.execute(
                r#"INSERT INTO storage (blob_id, path, status, origin, size)
                   VALUES (?1, ?2, ?3, ?4, ?5)
                   ON CONFLICT (blob_id) DO UPDATE SET
                       path = excluded.path, status = excluded.status,
                       origin = excluded.origin, size = excluded.size"#,
                params![
                    file.blob.to_text(),
                    path_text(&file.path)?,
                    file.status.as_str(),
                    file.origin.as_str(),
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
        let changed = self
            .connection
            .execute(
                "UPDATE storage SET status = 'present' \
                 WHERE blob_id = ?1 AND status = 'downloading' AND path = ?2",
                params![blob.to_text(), path_text(path)?],
            )
            .await?;
        Ok(changed > 0)
    }

    /// A download will not end well: its row goes, if it still says
    /// `Downloading`. Returns the path of the file to delete.
    pub async fn abandon_download(&self, blob: BlobId) -> StorageResult<Option<PathBuf>> {
        let tx = self.connection.transaction().await?;
        let mut rows = tx
            .query(
                "SELECT path FROM storage WHERE blob_id = ?1 AND status = 'downloading'",
                [blob.to_text()],
            )
            .await?;
        let path = match rows.next().await? {
            Some(row) => Some(PathBuf::from(row.get::<String>(0)?)),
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
            .execute("DELETE FROM storage WHERE blob_id = ?1", [blob.to_text()])
            .await?;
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
                // Only if the row is still the one checked: a download may
                // have taken it meanwhile.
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
        let changed = self
            .connection
            .execute(
                "UPDATE storage SET status = ?1 WHERE blob_id = ?2 AND status = ?3 AND path = ?4",
                params![
                    status.as_str(),
                    file.blob.to_text(),
                    file.status.as_str(),
                    path_text(&file.path)?
                ],
            )
            .await?;
        Ok(changed > 0)
    }

    /// Record `file` unless the device has the blob or downloads it
    /// already (its row says anything but `Missing`): to start a download,
    /// or to keep a file the app wrote itself. Returns whether it did.
    pub async fn claim(&self, file: &StoredFile) -> StorageResult<bool> {
        let changed = self
            .connection
            .execute(
                r#"INSERT INTO storage (blob_id, path, status, origin, size)
                   VALUES (?1, ?2, ?3, ?4, ?5)
                   ON CONFLICT (blob_id) DO UPDATE SET
                       path = excluded.path, status = excluded.status,
                       origin = excluded.origin, size = excluded.size
                   WHERE storage.status = 'missing'"#,
                params![
                    file.blob.to_text(),
                    path_text(&file.path)?,
                    file.status.as_str(),
                    file.origin.as_str(),
                    size_sql(file.size)?
                ],
            )
            .await?;
        Ok(changed > 0)
    }

    /// Bytes of the files present, the user's and the app's.
    pub async fn present_bytes(&self) -> StorageResult<(u64, u64)> {
        let mut rows = self
            .connection
            .query(
                "SELECT origin, COALESCE(SUM(size), 0) FROM storage \
                 WHERE status = 'present' GROUP BY origin",
                (),
            )
            .await?;
        let (mut user, mut app) = (0, 0);
        while let Some(row) = rows.next().await? {
            let bytes = row.get::<i64>(1)?.max(0) as u64;
            match Origin::parse(&row.get::<String>(0)?)? {
                Origin::User => user = bytes,
                Origin::App => app = bytes,
            }
        }
        Ok((user, app))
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

fn read_row(row: &libsql::Row) -> StorageResult<StoredFile> {
    let blob: String = row.get(0)?;
    Ok(StoredFile {
        blob: BlobId::parse_text(&blob).map_err(|_| StorageError(format!("bad blob id {blob}")))?,
        path: PathBuf::from(row.get::<String>(1)?),
        status: Status::parse(&row.get::<String>(2)?)?,
        origin: Origin::parse(&row.get::<String>(3)?)?,
        size: row.get::<i64>(4)?.max(0) as u64,
    })
}

fn path_text(path: &Path) -> StorageResult<&str> {
    path.to_str()
        .ok_or_else(|| StorageError(format!("not a UTF-8 path: {}", path.display())))
}

fn size_sql(size: u64) -> StorageResult<i64> {
    i64::try_from(size).map_err(|_| StorageError(format!("size out of range: {size}")))
}
