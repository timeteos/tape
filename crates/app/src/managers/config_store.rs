use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use libsql::params;
use tape_core::ops::DeviceId;

use super::{Library, LibraryInfo};
use crate::{AppError, AppResult, LibraryStorageService};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CreateLibraryInput {
    pub name: String,
    pub db_path: Option<PathBuf>,
    pub files_path: Option<PathBuf>,
}

#[derive(Clone)]
pub(crate) struct ConfigStore {
    pub db_path: PathBuf,
    pub(crate) connection: Arc<libsql::Connection>,
}

impl ConfigStore {
    pub(crate) async fn open(db_path: PathBuf) -> AppResult<Self> {
        create_parent_dir(&db_path)?;
        let db_existed = db_path.exists();
        if !db_existed {
            eprintln!(
                "[tape-app] config store database does not exist, creating {}",
                db_path.display()
            );
        }

        let database = libsql::Builder::new_local(db_path.clone()).build().await?;
        let connection = database.connect()?;
        initialize_config_store(&connection).await?;

        if !db_existed {
            eprintln!(
                "[tape-app] config store database created {}",
                db_path.display()
            );
        }

        Ok(Self {
            db_path,
            connection: Arc::new(connection),
        })
    }

    pub async fn libraries(&self) -> AppResult<Vec<LibraryInfo>> {
        let mut rows = self
            .connection
            .query(
                r#"
                SELECT id, name, db_path, created_at_ms, last_synced_ms
                FROM libraries
                ORDER BY created_at_ms ASC, id ASC
                "#,
                (),
            )
            .await?;

        let mut libraries = Vec::new();
        while let Some(row) = rows.next().await? {
            libraries.push(library_info_from_row(row)?);
        }
        Ok(libraries)
    }

    pub async fn active_library(&self) -> AppResult<Option<LibraryInfo>> {
        let mut rows = self
            .connection
            .query(
                r#"
                SELECT libraries.id, libraries.name, libraries.db_path, libraries.created_at_ms, libraries.last_synced_ms
                FROM libraries
                JOIN config_store_meta ON config_store_meta.key = 'active_library_id'
                    AND config_store_meta.value = CAST(libraries.id AS TEXT)
                LIMIT 1
                "#,
                (),
            )
            .await?;

        if let Some(row) = rows.next().await? {
            return Ok(Some(library_info_from_row(row)?));
        }

        let libraries = self.libraries().await?;
        if libraries.len() == 1 {
            let library = libraries[0].clone();
            eprintln!(
                "[tape-app] config store has one library and no active library; selecting library_id={}",
                library.id
            );
            self.set_active_library(library.id).await?;
            return Ok(Some(library));
        }

        if !libraries.is_empty() {
            eprintln!(
                "[tape-app] config store has {} libraries but no active library",
                libraries.len()
            );
        }

        Ok(None)
    }

    pub async fn load_db(
        &self,
        input: LibraryInfo,
        device_id: DeviceId,
        device_name: impl Into<String>,
        storage: Arc<dyn LibraryStorageService>,
    ) -> AppResult<Library> {
        Library::open(input, device_id, device_name, storage).await
    }

    pub(crate) fn default_library_db_path(&self) -> PathBuf {
        self.db_path
            .parent()
            .map(|parent| parent.join("libraries").join("default").join("catalog.db"))
            .unwrap_or_else(|| PathBuf::from("libraries/default/catalog.db"))
    }

    pub async fn create(&self, input: CreateLibraryInput) -> AppResult<LibraryInfo> {
        let Some(db_path) = input.db_path else {
            return Err(AppError::new("library database path is required"));
        };
        let name = input.name.trim().to_owned();
        if name.is_empty() {
            return Err(AppError::new("library name is required"));
        }

        if let Some(parent) = db_path.parent() {
            std::fs::create_dir_all(parent).map_err(|error| {
                AppError::new(format!(
                    "failed to create library directory {}: {error}",
                    parent.display()
                ))
            })?;
        }

        let now = system_time_to_ms(SystemTime::now())?;
        let db_path_text = db_path.to_string_lossy().to_string();
        eprintln!(
            "[tape-app] adding library record name={} db={}",
            name,
            db_path.display()
        );
        self.connection
            .execute(
                r#"
                INSERT INTO libraries (name, db_path, created_at_ms, last_synced_ms)
                VALUES (?1, ?2, ?3, NULL)
                ON CONFLICT(db_path) DO UPDATE SET name = excluded.name
                "#,
                params![name.as_str(), db_path_text.as_str(), now],
            )
            .await?;

        let library = self
            .library_by_db_path(&db_path_text)
            .await?
            .ok_or_else(|| AppError::new("created library record could not be loaded"))?;
        self.set_active_library(library.id).await?;
        Ok(library)
    }

    // User settings and app-state persistence belong here too.

    /// This device's id, used in every library it opens.
    ///
    /// Drawn at random the first time. The store also keeps a fingerprint
    /// of `machine_id` (an identifier the operating system gives this
    /// machine): when the data directory turns up on another machine
    /// (copied, or restored there by a phone backup), the fingerprint no
    /// longer matches and a new id is drawn, so two machines never write
    /// operations under the same id (docs/operations.md, "Device ids").
    pub(crate) async fn device_id(&self, machine_id: &str) -> AppResult<DeviceId> {
        let fingerprint = machine_fingerprint(machine_id);
        let stored_id = self
            .meta("device_id")
            .await?
            .and_then(|text| parse_device_id(&text));
        let stored_fingerprint = self.meta("machine_fingerprint").await?;
        if let Some(id) = stored_id
            && stored_fingerprint.as_deref() == Some(fingerprint.as_str())
        {
            return Ok(id);
        }
        let id = DeviceId(rand::random::<u64>());
        if let Some(previous) = stored_id {
            eprintln!(
                "[tape-app] this data directory was used on another machine as device {:016x}; \
                 this machine becomes device {:016x}",
                previous.0, id.0
            );
        }
        self.set_meta("device_id", &format!("{:016x}", id.0))
            .await?;
        self.set_meta("machine_fingerprint", &fingerprint).await?;
        Ok(id)
    }

    async fn meta(&self, key: &str) -> AppResult<Option<String>> {
        let mut rows = self
            .connection
            .query("SELECT value FROM config_store_meta WHERE key = ?1", [key])
            .await?;
        match rows.next().await? {
            Some(row) => Ok(Some(row.get(0)?)),
            None => Ok(None),
        }
    }

    async fn set_meta(&self, key: &str, value: &str) -> AppResult<()> {
        self.connection
            .execute(
                r#"
                INSERT INTO config_store_meta (key, value)
                VALUES (?1, ?2)
                ON CONFLICT(key) DO UPDATE SET value = excluded.value
                "#,
                [key, value],
            )
            .await?;
        Ok(())
    }

    async fn set_active_library(&self, library_id: u64) -> AppResult<()> {
        self.connection
            .execute(
                r#"
                INSERT INTO config_store_meta (key, value)
                VALUES ('active_library_id', ?1)
                ON CONFLICT(key) DO UPDATE SET value = excluded.value
                "#,
                params![library_id.to_string()],
            )
            .await?;
        Ok(())
    }

    async fn library_by_db_path(&self, db_path: &str) -> AppResult<Option<LibraryInfo>> {
        let mut rows = self
            .connection
            .query(
                r#"
                SELECT id, name, db_path, created_at_ms, last_synced_ms
                FROM libraries
                WHERE db_path = ?1
                LIMIT 1
                "#,
                params![db_path],
            )
            .await?;

        rows.next().await?.map(library_info_from_row).transpose()
    }
}

fn create_parent_dir(path: &Path) -> AppResult<()> {
    if path == Path::new(":memory:") {
        return Ok(());
    }

    let Some(parent) = path.parent() else {
        return Ok(());
    };

    if !parent.exists() {
        eprintln!(
            "[tape-app] config store directory does not exist, creating {}",
            parent.display()
        );
    }

    std::fs::create_dir_all(parent).map_err(|error| {
        AppError::new(format!(
            "failed to create config store directory {}: {error}",
            parent.display()
        ))
    })
}

async fn initialize_config_store(connection: &libsql::Connection) -> AppResult<()> {
    connection
        .execute(
            r#"
            CREATE TABLE IF NOT EXISTS config_store_meta (
                key TEXT PRIMARY KEY,
                value TEXT NOT NULL
            )
            "#,
            (),
        )
        .await?;
    connection
        .execute(
            r#"
            CREATE TABLE IF NOT EXISTS libraries (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                name TEXT NOT NULL,
                db_path TEXT NOT NULL UNIQUE,
                created_at_ms INTEGER NOT NULL,
                last_synced_ms INTEGER
            )
            "#,
            (),
        )
        .await?;
    connection
        .execute(
            r#"
            INSERT INTO config_store_meta (key, value)
            VALUES ('schema_version', '2')
            ON CONFLICT(key) DO UPDATE SET value = excluded.value
            "#,
            (),
        )
        .await?;
    Ok(())
}

/// A hash of the machine id, so that the raw identifier is not stored.
fn machine_fingerprint(machine_id: &str) -> String {
    let hash = blake3::derive_key("tape 2026-11 machine fingerprint", machine_id.as_bytes());
    hash[..16]
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

fn parse_device_id(text: &str) -> Option<DeviceId> {
    u64::from_str_radix(text, 16).ok().map(DeviceId)
}

fn library_info_from_row(row: libsql::Row) -> AppResult<LibraryInfo> {
    let id: i64 = row.get(0)?;
    let name = row.get(1)?;
    let db_path = PathBuf::from(row.get::<String>(2)?);
    let created_at_ms = row.get(3)?;
    let last_synced_ms = row.get::<Option<i64>>(4)?;

    Ok(LibraryInfo {
        id: u64::try_from(id).map_err(|_| AppError::new("library id is negative"))?,
        name,
        created_at: system_time_from_ms(created_at_ms)?,
        db_path,
        last_synced: last_synced_ms.map(system_time_from_ms).transpose()?,
    })
}

fn system_time_to_ms(time: SystemTime) -> AppResult<i64> {
    let duration = time
        .duration_since(UNIX_EPOCH)
        .map_err(|error| AppError::new(format!("system time is before the Unix epoch: {error}")))?;
    i64::try_from(duration.as_millis()).map_err(|_| AppError::new("timestamp is too large"))
}

fn system_time_from_ms(timestamp_ms: i64) -> AppResult<SystemTime> {
    let timestamp_ms =
        u64::try_from(timestamp_ms).map_err(|_| AppError::new("timestamp is negative"))?;
    Ok(UNIX_EPOCH + Duration::from_millis(timestamp_ms))
}

#[cfg(test)]
mod tests {
    use super::{ConfigStore, CreateLibraryInput};

    #[tokio::test]
    async fn open_creates_parent_directory_and_database_file() {
        let tempdir = tempfile::tempdir().unwrap();
        let db_path = tempdir.path().join("missing").join("config.db");

        let _store = ConfigStore::open(db_path.clone()).await.unwrap();

        assert!(db_path.parent().unwrap().exists());
        assert!(db_path.exists());
    }

    #[tokio::test]
    async fn create_library_sets_active_library() {
        let tempdir = tempfile::tempdir().unwrap();
        let store = ConfigStore::open(tempdir.path().join("config.db"))
            .await
            .unwrap();
        let library_db = tempdir
            .path()
            .join("libraries")
            .join("default")
            .join("catalog.db");

        let created = store
            .create(CreateLibraryInput {
                name: "Tape Library".to_owned(),
                db_path: Some(library_db.clone()),
                files_path: None,
            })
            .await
            .unwrap();

        assert_eq!(created.db_path, library_db);
        assert_eq!(store.libraries().await.unwrap(), vec![created.clone()]);
        assert_eq!(store.active_library().await.unwrap(), Some(created));
    }

    #[tokio::test]
    async fn the_device_id_is_kept_on_the_same_machine_and_redrawn_on_another() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.db");
        let store = ConfigStore::open(path.clone()).await.unwrap();
        let first = store.device_id("machine-a").await.unwrap();
        assert_eq!(store.device_id("machine-a").await.unwrap(), first);
        drop(store);

        // Reopened on the same machine (restarted, or restored from a
        // backup there): same id.
        let store = ConfigStore::open(path.clone()).await.unwrap();
        assert_eq!(store.device_id("machine-a").await.unwrap(), first);

        // The same directory on another machine: a new id, kept from then
        // on.
        let second = store.device_id("machine-b").await.unwrap();
        assert_ne!(second, first);
        assert_eq!(store.device_id("machine-b").await.unwrap(), second);
    }

    #[tokio::test]
    async fn two_fresh_stores_draw_different_ids() {
        let dir = tempfile::tempdir().unwrap();
        let a = ConfigStore::open(dir.path().join("a.db")).await.unwrap();
        let b = ConfigStore::open(dir.path().join("b.db")).await.unwrap();
        assert_ne!(
            a.device_id("machine").await.unwrap(),
            b.device_id("machine").await.unwrap()
        );
    }
}
