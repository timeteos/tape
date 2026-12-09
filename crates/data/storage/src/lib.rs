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
//! Paths inside the files folder (`files_root`) are stored relative to it, so
//! the blobs folder can move (both on iOS reinstalls and when the user changes
//! the desktop files folder); any other path is stored absolute. Callers only
//! see absolute paths.
//!
//! The device database also remembers the sources imported on this device
//! ([`ImportedSource`]), so that importing a folder again skips the files
//! already imported without opening them.
//!
//! The storage does what it is told; deciding what to download or delete is
//! the app's job. The one thing it does on its own is keep `Present` and
//! `Missing` true when it looks a file up ([`Storage::locate`]).

use std::collections::{HashMap, HashSet};
use std::fmt;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use tape_core::ops::BlobId;
use tape_db::TransactionMode;
use toasty::Db;

pub mod schema;
use schema::{FileRow, SourceRow};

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

/// An image's size in pixels.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ImageSize {
    pub width: u32,
    pub height: u32,
}

impl ImageSize {
    /// Width over height.
    pub fn ratio(self) -> f32 {
        self.width as f32 / self.height as f32
    }
}

/// A row of the table.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoredFile {
    pub blob: BlobId,
    pub path: PathBuf,
    pub status: Status,
    pub size: u64,
    /// The pixel size of an image file, `None` for audio. It describes the
    /// blob's content, so it outlives every status change.
    pub image: Option<ImageSize>,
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

impl From<toasty::Error> for StorageError {
    fn from(error: toasty::Error) -> Self {
        Self(error.to_string())
    }
}

/// Rows looked up per query, below SQLite's limit on parameters.
const CHUNK: usize = 500;

/// The device's files, stored in its shared database.
#[derive(Clone)]
pub struct Storage {
    db: Db,
    /// A separate reader for the hot bulk lookup, serialized across clones.
    reader: Arc<tokio::sync::Mutex<turso::Connection>>,
    root: PathBuf,
}

impl Storage {
    pub async fn open(path: &Path, files_root: &Path) -> StorageResult<Self> {
        let (db, reader) = schema::open(path).await?;
        Ok(Self {
            db,
            reader: Arc::new(tokio::sync::Mutex::new(reader)),
            root: files_root.to_owned(),
        })
    }

    pub fn database(&self) -> &Db {
        &self.db
    }

    pub async fn in_memory() -> StorageResult<Self> {
        let (db, reader) = schema::open(Path::new(":memory:")).await?;
        Ok(Self {
            db,
            reader: Arc::new(tokio::sync::Mutex::new(reader)),
            root: PathBuf::from("/data-root"),
        })
    }

    pub async fn get(&self, blob: BlobId) -> StorageResult<Option<StoredFile>> {
        FileRow::filter_by_blob_id(blob.0.to_vec())
            .first()
            .exec(&mut self.db.clone())
            .await?
            .map(|row| row.into_file(&self.root))
            .transpose()
    }

    /// The rows of these blobs, for those that have one.
    pub async fn get_many(&self, blobs: &[BlobId]) -> StorageResult<HashMap<BlobId, StoredFile>> {
        let mut seen = HashSet::with_capacity(blobs.len());
        let blobs: Vec<_> = blobs
            .iter()
            .copied()
            .filter(|blob| seen.insert(*blob))
            .collect();
        let mut found = HashMap::with_capacity(blobs.len());
        if blobs.is_empty() {
            return Ok(found);
        }
        let reader = self.reader.lock().await;
        for chunk in blobs.chunks(CHUNK) {
            let placeholders = vec!["?"; chunk.len()].join(", ");
            let sql = format!(
                "SELECT blob_id, path, status, size, width, height FROM storage WHERE blob_id IN ({placeholders})"
            );
            let mut statement = reader.prepare_cached(sql).await?;
            let ids: Vec<_> = chunk
                .iter()
                .map(|blob| turso::Value::Blob(blob.0.to_vec()))
                .collect();
            let mut rows = statement.query(turso::params_from_iter(ids)).await?;
            while let Some(row) = rows.next().await? {
                let file = FileRow {
                    blob_id: row.get(0)?,
                    path: row.get(1)?,
                    status: row.get(2)?,
                    size: row.get(3)?,
                    width: row.get(4)?,
                    height: row.get(5)?,
                }
                .into_file(&self.root)?;
                found.insert(file.blob, file);
            }
        }
        Ok(found)
    }

    /// Present files at any of these paths.
    pub async fn present_at(&self, paths: &[PathBuf]) -> StorageResult<Vec<StoredFile>> {
        let mut found = Vec::new();
        let mut db = self.db.clone();
        for chunk in paths.chunks(CHUNK) {
            let texts = chunk
                .iter()
                .map(|path| stored_text(&self.root, path))
                .collect::<StorageResult<Vec<_>>>()?;
            let fields = FileRow::fields();
            for row in FileRow::filter(
                fields
                    .path()
                    .in_list(texts)
                    .and(fields.status().eq(Status::Present.as_str())),
            )
            .exec(&mut db)
            .await?
            {
                found.push(row.into_file(&self.root)?);
            }
        }
        Ok(found)
    }

    pub async fn with_status(&self, status: Status) -> StorageResult<Vec<StoredFile>> {
        let fields = FileRow::fields();
        FileRow::filter(fields.status().eq(status.as_str()))
            .order_by(fields.blob_id().asc())
            .exec(&mut self.db.clone())
            .await?
            .into_iter()
            .map(|row| row.into_file(&self.root))
            .collect()
    }

    /// Write or replace these rows in one transaction.
    pub async fn record(&self, files: &[StoredFile]) -> StorageResult<()> {
        let mut db = self.db.clone();
        let mut tx = db.transaction().await?;
        for file in files {
            self.write_file(file, &mut tx, false).await?;
        }
        tx.commit().await?;
        Ok(())
    }

    pub async fn set_status(&self, blob: BlobId, status: Status) -> StorageResult<()> {
        FileRow::filter_by_blob_id(blob.0.to_vec())
            .update()
            .status(status.as_str())
            .exec(&mut self.db.clone())
            .await?;
        Ok(())
    }

    /// Mark the download present, with the pixel size of its image, if its
    /// row still identifies this download.
    pub async fn finish_download(
        &self,
        blob: BlobId,
        path: &Path,
        image: Option<ImageSize>,
    ) -> StorageResult<bool> {
        self.finish(&mut self.db.clone(), blob, path, image).await
    }

    /// Mark these completed downloads present together, each with the pixel
    /// size of its image. Results are in input order, with false if a row no
    /// longer describes the download.
    pub async fn finish_downloads(
        &self,
        downloads: &[(BlobId, &Path, Option<ImageSize>)],
    ) -> StorageResult<Vec<bool>> {
        let mut db = self.db.clone();
        let mut tx = db.transaction().await?;
        let mut finished = Vec::with_capacity(downloads.len());
        for &(blob, path, image) in downloads {
            finished.push(self.finish(&mut tx, blob, path, image).await?);
        }
        tx.commit().await?;
        Ok(finished)
    }

    /// Remove an active download and return its file path for cleanup.
    pub async fn abandon_download(&self, blob: BlobId) -> StorageResult<Option<PathBuf>> {
        let mut db = self.db.clone();
        let mut tx = db
            .transaction_builder()
            .mode(TransactionMode::Immediate)
            .begin()
            .await?;
        let entry = FileRow::filter_by_blob_id(blob.0.to_vec());
        let row = entry.clone().first().exec(&mut tx).await?;
        let path = if let Some(row) = row.filter(|row| row.status == Status::Downloading.as_str()) {
            entry.delete().exec(&mut tx).await?;
            Some(self.root.join(row.path))
        } else {
            None
        };
        tx.commit().await?;
        Ok(path)
    }

    pub async fn remove(&self, blob: BlobId) -> StorageResult<()> {
        FileRow::filter_by_blob_id(blob.0.to_vec())
            .delete()
            .exec(&mut self.db.clone())
            .await?;
        Ok(())
    }

    /// Forget the row only if its file is missing.
    pub async fn forget_missing(&self, blob: BlobId) -> StorageResult<bool> {
        Ok(
            toasty::sql::statement("DELETE FROM storage WHERE blob_id = ?1 AND status = 'missing'")
                .bind(blob.0.to_vec())
                .exec(&mut self.db.clone())
                .await?
                > 0,
        )
    }

    pub async fn remove_many(&self, blobs: &[BlobId]) -> StorageResult<()> {
        let mut db = self.db.clone();
        let mut tx = db.transaction().await?;
        for chunk in blobs.chunks(CHUNK) {
            let ids: Vec<_> = chunk.iter().map(|blob| blob.0.to_vec()).collect();
            FileRow::filter(FileRow::fields().blob_id().in_list(ids))
                .delete()
                .exec(&mut tx)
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

    /// Change the status only if the path and previous status still match.
    pub async fn change_status(&self, file: &StoredFile, status: Status) -> StorageResult<bool> {
        self.replace_status(file.blob, &file.path, file.status, status)
            .await
    }

    async fn replace_status(
        &self,
        blob: BlobId,
        path: &Path,
        before: Status,
        after: Status,
    ) -> StorageResult<bool> {
        self.update_status(&mut self.db.clone(), blob, path, before, after)
            .await
    }

    async fn update_status(
        &self,
        db: &mut dyn toasty::Executor,
        blob: BlobId,
        path: &Path,
        before: Status,
        after: Status,
    ) -> StorageResult<bool> {
        Ok(toasty::sql::statement(
            "UPDATE storage SET status = ?1 WHERE blob_id = ?2 AND status = ?3 AND path = ?4",
        )
        .bind(after.as_str())
        .bind(blob.0.to_vec())
        .bind(before.as_str())
        .bind(stored_text(&self.root, path)?)
        .exec(db)
        .await?
            > 0)
    }

    async fn finish(
        &self,
        db: &mut dyn toasty::Executor,
        blob: BlobId,
        path: &Path,
        image: Option<ImageSize>,
    ) -> StorageResult<bool> {
        let (width, height) = image_sql(image);
        Ok(toasty::sql::statement(
            "UPDATE storage SET status = 'present', width = ?1, height = ?2
             WHERE blob_id = ?3 AND status = 'downloading' AND path = ?4",
        )
        .bind_typed(width, INTEGER)
        .bind_typed(height, INTEGER)
        .bind(blob.0.to_vec())
        .bind(stored_text(&self.root, path)?)
        .exec(db)
        .await?
            > 0)
    }

    /// Start downloads, each only if there is no row for its blob, in one
    /// transaction. Results are in input order.
    pub async fn claim_many(&self, files: &[StoredFile]) -> StorageResult<Vec<bool>> {
        let mut db = self.db.clone();
        let mut tx = db.transaction().await?;
        let mut claimed = Vec::with_capacity(files.len());
        for file in files {
            claimed.push(self.write_file(file, &mut tx, true).await?);
        }
        tx.commit().await?;
        Ok(claimed)
    }

    /// Claim an imported file if the row is absent or missing.
    pub async fn claim_for_import(&self, file: &StoredFile) -> StorageResult<bool> {
        let (width, height) = image_sql(file.image);
        Ok(toasty::sql::statement(
            "INSERT INTO storage (blob_id, path, status, size, width, height)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)
             ON CONFLICT (blob_id) DO UPDATE SET
                 path = excluded.path, status = excluded.status, size = excluded.size,
                 width = excluded.width, height = excluded.height
             WHERE storage.status = 'missing'",
        )
        .bind(file.blob.0.to_vec())
        .bind(stored_text(&self.root, &file.path)?)
        .bind(file.status.as_str())
        .bind(size_sql(file.size)?)
        .bind_typed(width, INTEGER)
        .bind_typed(height, INTEGER)
        .exec(&mut self.db.clone())
        .await?
            > 0)
    }

    async fn write_file(
        &self,
        file: &StoredFile,
        db: &mut dyn toasty::Executor,
        only_if_absent: bool,
    ) -> StorageResult<bool> {
        let (width, height) = image_sql(file.image);
        let upsert = FileRow::upsert_by_blob_id(file.blob.0.to_vec())
            .path(stored_text(&self.root, &file.path)?)
            .status(file.status.as_str())
            .size(size_sql(file.size)?)
            .width(width)
            .height(height);
        if only_if_absent {
            return Ok(upsert.or_ignore().exec(db).await?.is_some());
        }
        upsert.exec(db).await?;
        Ok(true)
    }

    pub async fn imported_sources(
        &self,
        paths: &[PathBuf],
    ) -> StorageResult<HashMap<PathBuf, ImportedSource>> {
        let mut found = HashMap::new();
        let mut db = self.db.clone();
        for chunk in paths.chunks(CHUNK) {
            let texts = chunk
                .iter()
                .map(|path| path_text(path).map(str::to_owned))
                .collect::<StorageResult<Vec<_>>>()?;
            for row in SourceRow::filter(SourceRow::fields().path().in_list(texts))
                .exec(&mut db)
                .await?
            {
                let path = PathBuf::from(row.path);
                found.insert(
                    path.clone(),
                    ImportedSource {
                        path,
                        size: row.size.max(0) as u64,
                        modified: row.modified,
                        blob: parse_blob(row.blob_id)?,
                    },
                );
            }
        }
        Ok(found)
    }

    pub async fn record_imported_sources(&self, sources: &[ImportedSource]) -> StorageResult<()> {
        let mut db = self.db.clone();
        let mut tx = db.transaction().await?;
        for source in sources {
            SourceRow::upsert_by_path(path_text(&source.path)?)
                .size(size_sql(source.size)?)
                .modified(source.modified)
                .blob_id(source.blob.0.to_vec())
                .exec(&mut tx)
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

impl FileRow {
    fn into_file(self, root: &Path) -> StorageResult<StoredFile> {
        Ok(StoredFile {
            blob: parse_blob(self.blob_id)?,
            path: root.join(self.path),
            status: Status::parse(&self.status)?,
            size: self.size.max(0) as u64,
            image: match (self.width, self.height) {
                (Some(width), Some(height)) => Some(ImageSize {
                    width: width.max(0) as u32,
                    height: height.max(0) as u32,
                }),
                _ => None,
            },
        })
    }
}

/// The type of a possibly null integer bound in raw SQL, which cannot be
/// inferred from a null.
const INTEGER: toasty_core::schema::db::Type = toasty_core::schema::db::Type::Integer(8);

fn image_sql(image: Option<ImageSize>) -> (Option<i64>, Option<i64>) {
    (
        image.map(|image| i64::from(image.width)),
        image.map(|image| i64::from(image.height)),
    )
}

fn parse_blob(bytes: Vec<u8>) -> StorageResult<BlobId> {
    bytes.try_into().map(BlobId).map_err(|bytes: Vec<u8>| {
        StorageError(format!("blob id has {} bytes, expected 32", bytes.len()))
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
