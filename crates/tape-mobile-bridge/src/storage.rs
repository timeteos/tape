use std::fs;
use std::path::{Path, PathBuf};

use tape_app::{AppError, AppFuture, AppStorage, ImportReadyDatabase, StorageFileMetadata};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AndroidAppStorage {
    catalog_db_path: PathBuf,
    blob_root: PathBuf,
    artwork_cache_dir: PathBuf,
    database_staging_dir: PathBuf,
}

impl AndroidAppStorage {
    pub fn new(
        catalog_db_path: impl Into<PathBuf>,
        blob_root: impl Into<PathBuf>,
        cache_root: impl Into<PathBuf>,
    ) -> Self {
        let catalog_db_path = catalog_db_path.into();
        let cache_root = cache_root.into();
        let database_staging_dir = catalog_db_path
            .parent()
            .map(|parent| parent.join("database-imports"))
            .unwrap_or_else(|| cache_root.join("database-imports"));
        Self {
            catalog_db_path,
            blob_root: blob_root.into(),
            artwork_cache_dir: cache_root.join("artwork"),
            database_staging_dir,
        }
    }

    fn incoming_database_path(&self) -> PathBuf {
        self.database_staging_dir.join("catalog.incoming.db")
    }

    fn import_ready_database_path(&self) -> PathBuf {
        self.database_staging_dir.join("catalog.import-ready.db")
    }
}

impl AppStorage for AndroidAppStorage {
    fn catalog_db_path(&self) -> PathBuf {
        self.catalog_db_path.clone()
    }

    fn blob_root(&self) -> PathBuf {
        self.blob_root.clone()
    }

    fn artwork_cache_dir(&self) -> PathBuf {
        self.artwork_cache_dir.clone()
    }

    fn incoming_database_download_path<'a>(&'a self) -> AppFuture<'a, Result<PathBuf, AppError>> {
        Box::pin(async move {
            create_dir_all(
                &self.database_staging_dir,
                "Android database staging directory",
            )?;
            let incoming_path = self.incoming_database_path();
            let import_path = self.import_ready_database_path();
            remove_file_if_exists(&incoming_path)?;
            remove_file_if_exists(&import_path)?;
            Ok(incoming_path)
        })
    }

    fn promote_incoming_database_for_import<'a>(
        &'a self,
        incoming_path: PathBuf,
    ) -> AppFuture<'a, Result<ImportReadyDatabase, AppError>> {
        Box::pin(async move {
            create_dir_all(
                &self.database_staging_dir,
                "Android database staging directory",
            )?;
            let import_path = self.import_ready_database_path();
            remove_file_if_exists(&import_path)?;
            fs::copy(&incoming_path, &import_path).map_err(|error| {
                AppError::new(format!(
                    "failed to promote Android downloaded database {} to import-ready path {}: {error}",
                    incoming_path.display(),
                    import_path.display()
                ))
            })?;
            sync_file(&import_path, "Android import-ready database")?;
            let metadata = self.file_metadata(import_path.clone()).await.ok();
            Ok(ImportReadyDatabase {
                incoming_path,
                import_path,
                metadata,
            })
        })
    }

    fn cleanup_temporary_database_artifacts<'a>(
        &'a self,
        paths: Vec<PathBuf>,
    ) -> AppFuture<'a, Result<(), AppError>> {
        Box::pin(async move {
            for path in paths {
                remove_file_if_exists(&path)?;
            }
            Ok(())
        })
    }

    fn file_metadata<'a>(
        &'a self,
        path: PathBuf,
    ) -> AppFuture<'a, Result<StorageFileMetadata, AppError>> {
        Box::pin(async move {
            let metadata = fs::metadata(&path).map_err(|error| {
                AppError::new(format!(
                    "failed to read Android file metadata for {}: {error}",
                    path.display()
                ))
            })?;
            Ok(StorageFileMetadata {
                len: metadata.len(),
                readonly: metadata.permissions().readonly(),
            })
        })
    }
}

fn create_dir_all(path: &Path, label: &str) -> Result<(), AppError> {
    fs::create_dir_all(path).map_err(|error| {
        AppError::new(format!(
            "failed to create {label} {}: {error}",
            path.display()
        ))
    })
}

fn remove_file_if_exists(path: &Path) -> Result<(), AppError> {
    match fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(AppError::new(format!(
            "failed to remove Android temporary file {}: {error}",
            path.display()
        ))),
    }
}

fn sync_file(path: &Path, label: &str) -> Result<(), AppError> {
    let file = fs::OpenOptions::new()
        .read(true)
        .open(path)
        .map_err(|error| {
            AppError::new(format!(
                "failed to open {label} {} for sync: {error}",
                path.display()
            ))
        })?;
    file.sync_all().map_err(|error| {
        AppError::new(format!(
            "failed to sync {label} {}: {error}",
            path.display()
        ))
    })
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::time::{SystemTime, UNIX_EPOCH};

    use tape_app::AppStorage;

    use super::AndroidAppStorage;

    #[tokio::test]
    async fn android_storage_stages_promotes_and_cleans_import_database() {
        let root = std::env::temp_dir().join(format!(
            "tape-android-storage-test-{}",
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .expect("clock should be after unix epoch")
                .as_nanos()
        ));
        let cache_root = root.join("cache");
        let storage = AndroidAppStorage::new(
            root.join("files").join("tape.db"),
            root.join("files").join("files"),
            &cache_root,
        );

        let incoming = storage
            .incoming_database_download_path()
            .await
            .expect("incoming path should be prepared");
        fs::write(&incoming, b"database").expect("incoming database should be writable");

        let import = storage
            .promote_incoming_database_for_import(incoming.clone())
            .await
            .expect("incoming database should be promoted");
        assert_eq!(import.incoming_path, incoming);
        assert_eq!(
            import.import_path,
            root.join("files")
                .join("database-imports")
                .join("catalog.import-ready.db")
        );
        assert_eq!(import.metadata.expect("metadata should be present").len, 8);

        storage
            .cleanup_temporary_database_artifacts(vec![incoming, import.import_path.clone()])
            .await
            .expect("temporary artifacts should be cleaned");
        assert!(!import.import_path.exists());

        let _ = fs::remove_dir_all(root);
    }
}
