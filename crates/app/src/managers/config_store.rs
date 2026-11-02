use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use std::collections::HashMap;
use std::net::SocketAddr;

use libsql::params;
use tape_core::ops::DeviceId;
use tape_network::PeerId;
use tape_network::identity::Identity;

use super::{Library, LibraryInfo};
use crate::{AppError, AppResult, LibraryStorageService};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CreateLibraryInput {
    pub name: String,
    pub db_path: Option<PathBuf>,
    pub files_path: Option<PathBuf>,
    /// The library's id on every device: `None` for a new library (one is
    /// drawn), the inviter's for a library joined with a pairing code.
    pub library_id: Option<String>,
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
                SELECT id, name, db_path, created_at_ms, last_synced_ms, library_id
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
                SELECT libraries.id, libraries.name, libraries.db_path, libraries.created_at_ms, libraries.last_synced_ms, libraries.library_id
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
        let library_id = input
            .library_id
            .unwrap_or_else(|| uuid::Uuid::new_v4().to_string());
        eprintln!(
            "[tape-app] adding library record name={} db={}",
            name,
            db_path.display()
        );
        self.connection
            .execute(
                r#"
                INSERT INTO libraries (name, db_path, created_at_ms, last_synced_ms, library_id)
                VALUES (?1, ?2, ?3, NULL, ?4)
                ON CONFLICT(db_path) DO UPDATE SET name = excluded.name, library_id = excluded.library_id
                "#,
                params![name.as_str(), db_path_text.as_str(), now, library_id.as_str()],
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

    /// This device's key pair, used in every library it opens: its public
    /// key is the device's identity on the network, and its hash the device
    /// id of its operations.
    ///
    /// Generated the first time. The store also keeps a fingerprint of
    /// `machine_id` (an identifier the operating system gives this
    /// machine): when the data directory turns up on another machine
    /// (copied, or restored there by a phone backup), the fingerprint no
    /// longer matches and a new key is generated, so two machines never
    /// share an identity (docs/operations.md, "Device id").
    pub(crate) async fn device_identity(&self, machine_id: &str) -> AppResult<Identity> {
        let fingerprint = machine_fingerprint(machine_id);
        let stored = self
            .meta("device_key")
            .await?
            .and_then(|text| hex_decode(&text))
            .and_then(|der| Identity::from_pkcs8(&der).ok());
        let stored_fingerprint = self.meta("machine_fingerprint").await?;
        if let Some(identity) = &stored
            && stored_fingerprint.as_deref() == Some(fingerprint.as_str())
        {
            return Ok(identity.clone());
        }
        let identity = Identity::generate().map_err(|error| AppError::new(error.to_string()))?;
        if let Some(previous) = stored {
            eprintln!(
                "[tape-app] this data directory was used on another machine as device {}; \
                 this machine becomes device {}",
                previous.device_id(),
                identity.device_id()
            );
        }
        self.set_meta("device_key", &hex_encode(identity.pkcs8()))
            .await?;
        self.set_meta("machine_fingerprint", &fingerprint).await?;
        Ok(identity)
    }

    /// This device's name: the one stored, or `default` stored the first
    /// time, so that it stays the same from one launch to the next.
    pub(crate) async fn device_name(&self, default: &str) -> AppResult<String> {
        if let Some(name) = self.meta("device_name").await?
            && !name.trim().is_empty()
        {
            return Ok(name);
        }
        self.set_meta("device_name", default).await?;
        Ok(default.to_owned())
    }

    /// Last known addresses of other devices, the most recent first.
    pub(crate) async fn peer_addresses(&self) -> AppResult<HashMap<PeerId, Vec<SocketAddr>>> {
        let mut rows = self
            .connection
            .query(
                "SELECT peer, address FROM peer_addresses ORDER BY peer, seen_ms DESC",
                (),
            )
            .await?;
        let mut addresses: HashMap<PeerId, Vec<SocketAddr>> = HashMap::new();
        while let Some(row) = rows.next().await? {
            let peer: String = row.get(0)?;
            let address: String = row.get(1)?;
            if let Ok(address) = address.parse() {
                addresses.entry(PeerId(peer)).or_default().push(address);
            }
        }
        Ok(addresses)
    }

    pub(crate) async fn remember_address(
        &self,
        peer: &PeerId,
        address: SocketAddr,
    ) -> AppResult<()> {
        let now = system_time_to_ms(SystemTime::now())?;
        self.connection
            .execute(
                r#"
                INSERT INTO peer_addresses (peer, address, seen_ms) VALUES (?1, ?2, ?3)
                ON CONFLICT(peer, address) DO UPDATE SET seen_ms = excluded.seen_ms
                "#,
                params![peer.0.as_str(), address.to_string(), now],
            )
            .await?;
        // Keep the most recent few.
        self.connection
            .execute(
                r#"
                DELETE FROM peer_addresses WHERE peer = ?1 AND address NOT IN (
                    SELECT address FROM peer_addresses WHERE peer = ?1
                    ORDER BY seen_ms DESC LIMIT ?2
                )
                "#,
                params![peer.0.as_str(), crate::sync::MAX_ADDRESSES as i64],
            )
            .await?;
        Ok(())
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
                SELECT id, name, db_path, created_at_ms, last_synced_ms, library_id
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
                last_synced_ms INTEGER,
                library_id TEXT NOT NULL
            )
            "#,
            (),
        )
        .await?;
    connection
        .execute(
            r#"
            CREATE TABLE IF NOT EXISTS peer_addresses (
                peer TEXT NOT NULL,
                address TEXT NOT NULL,
                seen_ms INTEGER NOT NULL,
                PRIMARY KEY (peer, address)
            )
            "#,
            (),
        )
        .await?;
    let mut rows = connection
        .query(
            "SELECT value FROM config_store_meta WHERE key = 'schema_version'",
            (),
        )
        .await?;
    let version: Option<String> = match rows.next().await? {
        Some(row) => Some(row.get(0)?),
        None => None,
    };
    drop(rows);
    if let Some(version) = version
        && version != CONFIG_SCHEMA_VERSION
    {
        return Err(AppError::new(format!(
            "this config database comes from an older build (schema {version}, expected \
             {CONFIG_SCHEMA_VERSION}); delete the app's data directory"
        )));
    }
    connection
        .execute(
            "INSERT OR IGNORE INTO config_store_meta (key, value) VALUES ('schema_version', ?1)",
            [CONFIG_SCHEMA_VERSION],
        )
        .await?;
    Ok(())
}

const CONFIG_SCHEMA_VERSION: &str = "3";

/// A hash of the machine id, so that the raw identifier is not stored.
fn machine_fingerprint(machine_id: &str) -> String {
    let hash = blake3::derive_key("tape 2026-11 machine fingerprint", machine_id.as_bytes());
    hash[..16]
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

fn hex_encode(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn hex_decode(text: &str) -> Option<Vec<u8>> {
    if !text.len().is_multiple_of(2) {
        return None;
    }
    (0..text.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(text.get(i..i + 2)?, 16).ok())
        .collect()
}

fn library_info_from_row(row: libsql::Row) -> AppResult<LibraryInfo> {
    let id: i64 = row.get(0)?;
    let name = row.get(1)?;
    let db_path = PathBuf::from(row.get::<String>(2)?);
    let created_at_ms = row.get(3)?;
    let last_synced_ms = row.get::<Option<i64>>(4)?;
    let library_id = row.get(5)?;

    Ok(LibraryInfo {
        id: u64::try_from(id).map_err(|_| AppError::new("library id is negative"))?,
        library_id,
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
    use super::{ConfigStore, CreateLibraryInput, PeerId, SocketAddr};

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
                library_id: None,
            })
            .await
            .unwrap();

        assert_eq!(created.db_path, library_db);
        assert_eq!(store.libraries().await.unwrap(), vec![created.clone()]);
        assert_eq!(store.active_library().await.unwrap(), Some(created));
    }

    #[tokio::test]
    async fn the_device_identity_is_kept_on_the_same_machine_and_redrawn_on_another() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.db");
        let store = ConfigStore::open(path.clone()).await.unwrap();
        let key = |store: &ConfigStore, machine: &'static str| {
            let store = store.clone();
            async move { store.device_identity(machine).await.unwrap().key() }
        };
        let first = key(&store, "machine-a").await;
        assert_eq!(key(&store, "machine-a").await, first);
        drop(store);

        // Reopened on the same machine (restarted, or restored from a
        // backup there): same identity.
        let store = ConfigStore::open(path.clone()).await.unwrap();
        assert_eq!(key(&store, "machine-a").await, first);

        // The same directory on another machine: a new identity, kept from
        // then on.
        let second = key(&store, "machine-b").await;
        assert_ne!(second, first);
        assert_eq!(key(&store, "machine-b").await, second);
    }

    #[tokio::test]
    async fn addresses_are_remembered_most_recent_first() {
        let dir = tempfile::tempdir().unwrap();
        let store = ConfigStore::open(dir.path().join("config.db"))
            .await
            .unwrap();
        let peer = PeerId::from("00000000000000aa");
        let old: SocketAddr = "192.168.1.20:47474".parse().unwrap();
        let new: SocketAddr = "192.168.1.31:47474".parse().unwrap();
        store.remember_address(&peer, old).await.unwrap();
        tokio::time::sleep(std::time::Duration::from_millis(5)).await;
        store.remember_address(&peer, new).await.unwrap();
        assert_eq!(store.peer_addresses().await.unwrap()[&peer], vec![new, old]);
        // Only the most recent few are kept.
        for last in 40..50u8 {
            tokio::time::sleep(std::time::Duration::from_millis(2)).await;
            let address = SocketAddr::from(([192, 168, 1, last], 47474));
            store.remember_address(&peer, address).await.unwrap();
        }
        let kept = &store.peer_addresses().await.unwrap()[&peer];
        assert_eq!(kept.len(), crate::sync::MAX_ADDRESSES);
        assert_eq!(kept[0], SocketAddr::from(([192, 168, 1, 49], 47474)));
    }

    #[tokio::test]
    async fn two_fresh_stores_draw_different_ids() {
        let dir = tempfile::tempdir().unwrap();
        let a = ConfigStore::open(dir.path().join("a.db")).await.unwrap();
        let b = ConfigStore::open(dir.path().join("b.db")).await.unwrap();
        assert_ne!(
            a.device_identity("machine").await.unwrap().key(),
            b.device_identity("machine").await.unwrap().key()
        );
    }
}
