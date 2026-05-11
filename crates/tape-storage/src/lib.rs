use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::sync::{Arc, RwLock};

use libsql::{Builder, Connection, params};
use serde::{Deserialize, Serialize};
use tape_catalog::CatalogError;
use tape_core::{ImportReadyDatabase, NodeId, StorageFileMetadata};
use uuid::Uuid;

pub type StorageFuture<'a, T> = Pin<Box<dyn std::future::Future<Output = T> + Send + 'a>>;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LibraryNode {
    pub node_id: NodeId,
    pub name: String,
    pub last_synced_unix_ms: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Library {
    pub id: Uuid,
    pub created_at_unix_ms: i64,
    pub label: String,
    pub nodes: Vec<LibraryNode>,
    pub db_path: PathBuf,
    pub selected: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TapeStorageConfig {
    pub registry_db_path: PathBuf,
    pub initial_library_label: String,
    pub initial_catalog_db_path: PathBuf,
    pub blob_root: PathBuf,
    pub artwork_cache_dir: PathBuf,
    pub database_staging_dir: Option<PathBuf>,
}

pub trait TapeStorage: Send + Sync {
    fn library(&self) -> Option<Library>;

    fn libraries(&self) -> Vec<Library>;

    fn catalog_db_path(&self) -> Option<PathBuf>;

    fn blob_root(&self) -> PathBuf;

    fn artwork_cache_dir(&self) -> PathBuf;

    fn incoming_database_download_path<'a>(
        &'a self,
    ) -> StorageFuture<'a, Result<PathBuf, CatalogError>>;

    fn promote_incoming_database_for_import<'a>(
        &'a self,
        incoming_path: PathBuf,
    ) -> StorageFuture<'a, Result<ImportReadyDatabase, CatalogError>>;

    fn cleanup_temporary_database_artifacts<'a>(
        &'a self,
        paths: Vec<PathBuf>,
    ) -> StorageFuture<'a, Result<(), CatalogError>>;

    fn add_library<'a>(
        &'a self,
        library: Library,
    ) -> StorageFuture<'a, Result<PathBuf, CatalogError>>;

    fn select_library<'a>(
        &'a self,
        library_id: Uuid,
    ) -> StorageFuture<'a, Result<Library, CatalogError>>;

    fn update_library_nodes<'a>(
        &'a self,
        library_id: Uuid,
        nodes: Vec<LibraryNode>,
    ) -> StorageFuture<'a, Result<(), CatalogError>>;

    fn file_metadata<'a>(
        &'a self,
        path: PathBuf,
    ) -> StorageFuture<'a, Result<StorageFileMetadata, CatalogError>>;
}

#[derive(Clone)]
pub struct NativeTapeStorage {
    inner: Arc<NativeTapeStorageInner>,
}

struct NativeTapeStorageInner {
    connection: Connection,
    libraries: RwLock<Vec<Library>>,
    blob_root: PathBuf,
    artwork_cache_dir: PathBuf,
    staging_root: PathBuf,
}

impl NativeTapeStorage {
    pub async fn open(config: TapeStorageConfig) -> Result<Self, CatalogError> {
        create_parent_dir(&config.registry_db_path).await?;
        create_parent_dir(&config.initial_catalog_db_path).await?;
        tokio::fs::create_dir_all(&config.blob_root)
            .await
            .map_err(|error| {
                CatalogError::Store(format!(
                    "failed to create blob root {}: {error}",
                    config.blob_root.display()
                ))
            })?;
        tokio::fs::create_dir_all(&config.artwork_cache_dir)
            .await
            .map_err(|error| {
                CatalogError::Store(format!(
                    "failed to create artwork cache directory {}: {error}",
                    config.artwork_cache_dir.display()
                ))
            })?;

        let db = Builder::new_local(&config.registry_db_path)
            .build()
            .await
            .map_err(storage_error)?;
        let connection = db.connect().map_err(storage_error)?;
        migrate_registry(&connection).await?;

        let mut libraries = load_libraries(&connection).await?;
        if !libraries.is_empty() && !libraries.iter().any(|library| library.selected) {
            let first_id = libraries[0].id;
            connection
                .execute(
                    "UPDATE libraries SET selected = CASE WHEN id = ?1 THEN 1 ELSE 0 END",
                    params![first_id.to_string()],
                )
                .await
                .map_err(storage_error)?;
            libraries = load_libraries(&connection).await?;
        }

        Ok(Self {
            inner: Arc::new(NativeTapeStorageInner {
                connection,
                libraries: RwLock::new(libraries),
                blob_root: config.blob_root,
                artwork_cache_dir: config.artwork_cache_dir,
                staging_root: config
                    .database_staging_dir
                    .unwrap_or_else(|| default_staging_root_for_db(&config.registry_db_path)),
            }),
        })
    }

    pub fn selected_library(&self) -> Option<Library> {
        self.inner
            .libraries
            .read()
            .expect("storage library cache lock poisoned")
            .iter()
            .find(|library| library.selected)
            .cloned()
            .or_else(|| {
                self.inner
                    .libraries
                    .read()
                    .expect("storage library cache lock poisoned")
                    .first()
                    .cloned()
            })
    }

    fn incoming_database_path(&self) -> PathBuf {
        self.inner.staging_root.join("catalog.incoming.db")
    }

    fn import_ready_database_path(&self) -> PathBuf {
        self.inner.staging_root.join("catalog.import-ready.db")
    }
}

impl TapeStorage for NativeTapeStorage {
    fn library(&self) -> Option<Library> {
        self.selected_library()
    }

    fn libraries(&self) -> Vec<Library> {
        self.inner
            .libraries
            .read()
            .expect("storage library cache lock poisoned")
            .clone()
    }

    fn catalog_db_path(&self) -> Option<PathBuf> {
        self.selected_library().map(|library| library.db_path)
    }

    fn blob_root(&self) -> PathBuf {
        self.inner.blob_root.clone()
    }

    fn artwork_cache_dir(&self) -> PathBuf {
        self.inner.artwork_cache_dir.clone()
    }

    fn incoming_database_download_path<'a>(
        &'a self,
    ) -> StorageFuture<'a, Result<PathBuf, CatalogError>> {
        Box::pin(async move {
            tokio::fs::create_dir_all(&self.inner.staging_root)
                .await
                .map_err(|error| {
                    CatalogError::Store(format!(
                        "failed to create database staging directory {}: {error}",
                        self.inner.staging_root.display()
                    ))
                })?;
            let incoming_path = self.incoming_database_path();
            let import_path = self.import_ready_database_path();
            remove_file_if_exists(&incoming_path).await?;
            remove_file_if_exists(&import_path).await?;
            Ok(incoming_path)
        })
    }

    fn promote_incoming_database_for_import<'a>(
        &'a self,
        incoming_path: PathBuf,
    ) -> StorageFuture<'a, Result<ImportReadyDatabase, CatalogError>> {
        Box::pin(async move {
            tokio::fs::create_dir_all(&self.inner.staging_root)
                .await
                .map_err(|error| {
                    CatalogError::Store(format!(
                        "failed to create database staging directory {}: {error}",
                        self.inner.staging_root.display()
                    ))
                })?;
            let import_path = self.import_ready_database_path();
            remove_file_if_exists(&import_path).await?;
            tokio::fs::copy(&incoming_path, &import_path)
                .await
                .map_err(|error| {
                    CatalogError::Store(format!(
                        "failed to promote downloaded database {} to import-ready path {}: {error}",
                        incoming_path.display(),
                        import_path.display()
                    ))
                })?;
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
    ) -> StorageFuture<'a, Result<(), CatalogError>> {
        Box::pin(async move {
            for path in paths {
                remove_file_if_exists(&path).await?;
            }
            Ok(())
        })
    }

    fn add_library<'a>(
        &'a self,
        library: Library,
    ) -> StorageFuture<'a, Result<PathBuf, CatalogError>> {
        Box::pin(async move {
            create_parent_dir(&library.db_path).await?;
            insert_library(&self.inner.connection, &library).await?;
            if library.selected {
                select_library(&self.inner.connection, library.id).await?;
            }
            let libraries = load_libraries(&self.inner.connection).await?;
            *self
                .inner
                .libraries
                .write()
                .expect("storage library cache lock poisoned") = libraries;
            Ok(library.db_path)
        })
    }

    fn select_library<'a>(
        &'a self,
        library_id: Uuid,
    ) -> StorageFuture<'a, Result<Library, CatalogError>> {
        Box::pin(async move {
            let exists = self
                .libraries()
                .into_iter()
                .any(|library| library.id == library_id);
            if !exists {
                return Err(CatalogError::Store(format!(
                    "unknown library id {library_id}"
                )));
            }
            select_library(&self.inner.connection, library_id).await?;
            let libraries = load_libraries(&self.inner.connection).await?;
            let selected = libraries
                .iter()
                .find(|library| library.selected)
                .cloned()
                .ok_or_else(|| CatalogError::Store("no selected library".to_owned()))?;
            *self
                .inner
                .libraries
                .write()
                .expect("storage library cache lock poisoned") = libraries;
            Ok(selected)
        })
    }

    fn update_library_nodes<'a>(
        &'a self,
        library_id: Uuid,
        nodes: Vec<LibraryNode>,
    ) -> StorageFuture<'a, Result<(), CatalogError>> {
        Box::pin(async move {
            let mut libraries = self.libraries();
            let Some(library) = libraries
                .iter_mut()
                .find(|library| library.id == library_id)
            else {
                return Err(CatalogError::Store(format!(
                    "unknown library id {library_id}"
                )));
            };
            library.nodes = nodes;
            insert_library(&self.inner.connection, library).await?;
            let libraries = load_libraries(&self.inner.connection).await?;
            *self
                .inner
                .libraries
                .write()
                .expect("storage library cache lock poisoned") = libraries;
            Ok(())
        })
    }

    fn file_metadata<'a>(
        &'a self,
        path: PathBuf,
    ) -> StorageFuture<'a, Result<StorageFileMetadata, CatalogError>> {
        Box::pin(async move {
            let metadata = tokio::fs::metadata(&path).await.map_err(|error| {
                CatalogError::Store(format!(
                    "failed to read metadata for {}: {error}",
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

async fn migrate_registry(connection: &Connection) -> Result<(), CatalogError> {
    connection
        .execute_batch(
            r#"
            CREATE TABLE IF NOT EXISTS libraries (
                id TEXT PRIMARY KEY,
                created_at_unix_ms INTEGER NOT NULL,
                label TEXT NOT NULL,
                db_path TEXT NOT NULL,
                selected INTEGER NOT NULL DEFAULT 0
            );

            CREATE TABLE IF NOT EXISTS library_nodes (
                library_id TEXT NOT NULL,
                node_id TEXT NOT NULL,
                name TEXT NOT NULL,
                last_synced_unix_ms INTEGER,
                PRIMARY KEY (library_id, node_id),
                FOREIGN KEY (library_id) REFERENCES libraries(id) ON DELETE CASCADE
            );
            "#,
        )
        .await
        .map_err(storage_error)?;
    Ok(())
}

async fn load_libraries(connection: &Connection) -> Result<Vec<Library>, CatalogError> {
    let mut rows = connection
        .query(
            "SELECT id, created_at_unix_ms, label, db_path, selected FROM libraries ORDER BY created_at_unix_ms, label",
            params![],
        )
        .await
        .map_err(storage_error)?;
    let mut libraries = Vec::new();
    while let Some(row) = rows.next().await.map_err(storage_error)? {
        let id_text: String = row.get(0).map_err(storage_error)?;
        let id = Uuid::parse_str(&id_text).map_err(|error| {
            CatalogError::Store(format!("invalid library id {id_text}: {error}"))
        })?;
        let nodes = load_nodes(connection, id).await?;
        libraries.push(Library {
            id,
            created_at_unix_ms: row.get(1).map_err(storage_error)?,
            label: row.get(2).map_err(storage_error)?,
            db_path: PathBuf::from(row.get::<String>(3).map_err(storage_error)?),
            selected: row.get::<i64>(4).map_err(storage_error)? != 0,
            nodes,
        });
    }
    Ok(libraries)
}

async fn load_nodes(
    connection: &Connection,
    library_id: Uuid,
) -> Result<Vec<LibraryNode>, CatalogError> {
    let mut rows = connection
        .query(
            "SELECT node_id, name, last_synced_unix_ms FROM library_nodes WHERE library_id = ?1 ORDER BY name, node_id",
            params![library_id.to_string()],
        )
        .await
        .map_err(storage_error)?;
    let mut nodes = Vec::new();
    while let Some(row) = rows.next().await.map_err(storage_error)? {
        nodes.push(LibraryNode {
            node_id: NodeId(row.get::<String>(0).map_err(storage_error)?),
            name: row.get(1).map_err(storage_error)?,
            last_synced_unix_ms: row.get(2).map_err(storage_error)?,
        });
    }
    Ok(nodes)
}

async fn insert_library(connection: &Connection, library: &Library) -> Result<(), CatalogError> {
    connection
        .execute(
            r#"
            INSERT INTO libraries (id, created_at_unix_ms, label, db_path, selected)
            VALUES (?1, ?2, ?3, ?4, ?5)
            ON CONFLICT(id) DO UPDATE SET
                created_at_unix_ms = excluded.created_at_unix_ms,
                label = excluded.label,
                db_path = excluded.db_path,
                selected = excluded.selected
            "#,
            params![
                library.id.to_string(),
                library.created_at_unix_ms,
                library.label.as_str(),
                library.db_path.to_string_lossy().to_string(),
                if library.selected { 1_i64 } else { 0_i64 }
            ],
        )
        .await
        .map_err(storage_error)?;

    connection
        .execute(
            "DELETE FROM library_nodes WHERE library_id = ?1",
            params![library.id.to_string()],
        )
        .await
        .map_err(storage_error)?;
    for node in &library.nodes {
        connection
            .execute(
                r#"
                INSERT INTO library_nodes (library_id, node_id, name, last_synced_unix_ms)
                VALUES (?1, ?2, ?3, ?4)
                "#,
                params![
                    library.id.to_string(),
                    node.node_id.0.as_str(),
                    node.name.as_str(),
                    node.last_synced_unix_ms
                ],
            )
            .await
            .map_err(storage_error)?;
    }
    Ok(())
}

async fn select_library(connection: &Connection, library_id: Uuid) -> Result<(), CatalogError> {
    connection
        .execute(
            "UPDATE libraries SET selected = CASE WHEN id = ?1 THEN 1 ELSE 0 END",
            params![library_id.to_string()],
        )
        .await
        .map_err(storage_error)?;
    Ok(())
}

async fn create_parent_dir(path: &Path) -> Result<(), CatalogError> {
    if let Some(parent) = path.parent() {
        tokio::fs::create_dir_all(parent).await.map_err(|error| {
            CatalogError::Store(format!(
                "failed to create directory {}: {error}",
                parent.display()
            ))
        })?;
    }
    Ok(())
}

fn default_staging_root_for_db(db_path: &Path) -> PathBuf {
    db_path
        .parent()
        .map(|parent| parent.join(".tape-staging"))
        .unwrap_or_else(|| PathBuf::from(".tape-staging"))
}

async fn remove_file_if_exists(path: &Path) -> Result<(), CatalogError> {
    match tokio::fs::remove_file(path).await {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(CatalogError::Store(format!(
            "failed to remove temporary file {}: {error}",
            path.display()
        ))),
    }
}

fn storage_error(error: impl std::fmt::Display) -> CatalogError {
    CatalogError::Store(error.to_string())
}

#[cfg(test)]
mod tests {
    use super::{Library, LibraryNode, NativeTapeStorage, TapeStorage, TapeStorageConfig};
    use tape_core::NodeId;
    use uuid::Uuid;

    #[test]
    fn native_storage_initializes_registry_and_stages_import_database() {
        let tempdir = tempfile::tempdir().unwrap();
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();

        runtime.block_on(async {
            let storage = NativeTapeStorage::open(TapeStorageConfig {
                registry_db_path: tempdir.path().join("device.db"),
                initial_library_label: "Tape Library".to_owned(),
                initial_catalog_db_path: tempdir.path().join("libraries/default/catalog.db"),
                blob_root: tempdir.path().join("files"),
                artwork_cache_dir: tempdir.path().join("artwork"),
                database_staging_dir: Some(tempdir.path().join("staging")),
            })
            .await
            .unwrap();

            assert_eq!(storage.libraries().len(), 0);
            assert_eq!(storage.library(), None);
            assert_eq!(storage.catalog_db_path(), None);

            let incoming = storage.incoming_database_download_path().await.unwrap();
            std::fs::write(&incoming, b"database-bytes").unwrap();
            let import = storage
                .promote_incoming_database_for_import(incoming.clone())
                .await
                .unwrap();
            assert_eq!(import.incoming_path, incoming);
            assert_eq!(
                std::fs::read(&import.import_path).unwrap(),
                b"database-bytes"
            );
            assert_eq!(import.metadata.unwrap().len, 14);
            storage
                .cleanup_temporary_database_artifacts(vec![
                    import.incoming_path,
                    import.import_path.clone(),
                ])
                .await
                .unwrap();
            assert!(!incoming.exists());
            assert!(!import.import_path.exists());
        });
    }

    #[test]
    fn add_library_persists_and_selects_library() {
        let tempdir = tempfile::tempdir().unwrap();
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();

        runtime.block_on(async {
            let storage = NativeTapeStorage::open(TapeStorageConfig {
                registry_db_path: tempdir.path().join("device.db"),
                initial_library_label: "Default".to_owned(),
                initial_catalog_db_path: tempdir.path().join("default.db"),
                blob_root: tempdir.path().join("files"),
                artwork_cache_dir: tempdir.path().join("artwork"),
                database_staging_dir: None,
            })
            .await
            .unwrap();

            assert_eq!(storage.libraries().len(), 0);

            let first_id = Uuid::new_v4();
            let first_db_path = tempdir.path().join("first/catalog.db");
            storage
                .add_library(Library {
                    id: first_id,
                    created_at_unix_ms: 41,
                    label: "First".to_owned(),
                    nodes: Vec::new(),
                    db_path: first_db_path.clone(),
                    selected: true,
                })
                .await
                .unwrap();

            let id = Uuid::new_v4();
            let db_path = tempdir.path().join("second/catalog.db");
            storage
                .add_library(Library {
                    id,
                    created_at_unix_ms: 42,
                    label: "Second".to_owned(),
                    nodes: Vec::new(),
                    db_path: db_path.clone(),
                    selected: true,
                })
                .await
                .unwrap();

            assert_eq!(storage.libraries().len(), 2);
            assert_eq!(storage.library().unwrap().id, id);
            assert_eq!(storage.catalog_db_path(), Some(db_path));

            storage
                .update_library_nodes(
                    id,
                    vec![LibraryNode {
                        node_id: NodeId::from("node-a"),
                        name: "Device A".to_owned(),
                        last_synced_unix_ms: Some(123),
                    }],
                )
                .await
                .unwrap();
            assert_eq!(storage.library().unwrap().nodes.len(), 1);
            assert_eq!(storage.library().unwrap().nodes[0].name, "Device A");

            let selected = storage.select_library(first_id).await.unwrap();
            assert_eq!(selected.label, "First");
            assert_eq!(storage.library().unwrap().id, first_id);
            assert_eq!(storage.catalog_db_path(), Some(first_db_path));
        });
    }
}
