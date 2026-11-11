use std::path::{Path, PathBuf};

use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use tape_core::ops::DeviceId;

use std::collections::HashMap;
use std::net::SocketAddr;

use tape_network::PeerId;
use tape_network::identity::Identity;
use turso::{IntoParams, params};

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
    /// The data root: the folder of the device database. A path inside it
    /// is stored relative to it (see `tape_storage`).
    root: PathBuf,
    /// Shared with the device storage, and behind a lock for every read and
    /// write: a Turso connection serves one task at a time. A method holds
    /// the lock while it runs its statements, and must not call another
    /// method that takes it meanwhile.
    connection: tape_storage::SharedConnection,
    /// Which files this device has (ADR 0003): a table of this database.
    pub(crate) files: tape_storage::Storage,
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

        let path = db_path
            .to_str()
            .ok_or_else(|| AppError::new("the config store path is not UTF-8"))?;
        let database = turso::Builder::new_local(path).build().await?;
        let connection = database.connect()?;
        // Another connection may be reading or writing (an app closing in
        // the same process, a test): wait for it rather than fail at once.
        connection.busy_timeout(std::time::Duration::from_secs(5))?;
        initialize_config_store(&connection).await?;

        if !db_existed {
            eprintln!(
                "[tape-app] config store database created {}",
                db_path.display()
            );
        }

        let connection = Arc::new(tokio::sync::Mutex::new(connection));
        let root = db_path.parent().map(Path::to_owned).unwrap_or_default();
        let files = tape_storage::Storage::new(Arc::clone(&connection), root.clone())
            .await
            .map_err(|error| AppError::new(error.to_string()))?;
        let store = Self {
            db_path,
            root,
            connection,
            files,
        };
        store.forget_dead_libraries().await?;
        Ok(store)
    }

    /// At open: library paths written absolute inside the data root become
    /// relative (as `tape_storage` does for files), and the records of a
    /// library whose database file is not there are forgotten: left by a
    /// creation or a join that did not end, or by a data folder that moved
    /// before paths were relative.
    async fn forget_dead_libraries(&self) -> AppResult<()> {
        if let Some(root) = self.root.to_str().filter(|root| !root.is_empty()) {
            self.write(
                "UPDATE libraries SET db_path = substr(db_path, ?2 + 2) \
                 WHERE substr(db_path, 1, ?2 + 1) = ?1 || '/'",
                params![root, root.chars().count() as i64],
            )
            .await?;
        }
        for library in self.libraries().await? {
            if library.db_path.exists() {
                continue;
            }
            eprintln!(
                "[tape-app] forgetting library record {}: no database at {}",
                library.library_id,
                library.db_path.display()
            );
            self.write("DELETE FROM libraries WHERE id = ?1", [library.id as i64])
                .await?;
            self.write(
                "DELETE FROM config_store_meta \
                 WHERE key = 'active_library_id' AND value = ?1",
                [library.id.to_string()],
            )
            .await?;
            if !self
                .libraries()
                .await?
                .iter()
                .any(|other| other.library_id == library.library_id)
            {
                self.set_covers_wanted(&library.library_id, false).await?;
            }
        }
        Ok(())
    }

    /// A write statement, alone.
    async fn write(&self, sql: &str, params: impl IntoParams) -> AppResult<u64> {
        Ok(self.connection.lock().await.execute(sql, params).await?)
    }

    pub async fn libraries(&self) -> AppResult<Vec<LibraryInfo>> {
        let connection = self.connection.lock().await;
        let mut rows = connection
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
            libraries.push(library_info_from_row(&self.root, row)?);
        }
        Ok(libraries)
    }

    pub async fn active_library(&self) -> AppResult<Option<LibraryInfo>> {
        {
            let connection = self.connection.lock().await;
            let mut rows = connection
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
                return Ok(Some(library_info_from_row(&self.root, row)?));
            }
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
        storage: Arc<dyn LibraryStorageService>,
    ) -> AppResult<Library> {
        Library::open(input, storage, self.files.clone()).await
    }

    /// Where a library's database lives: one folder per membership,
    /// `libraries/<library id>/<device id>/`. Joining a library this device
    /// had a copy of writes a new folder; the old one is dropped only once
    /// the new one is the library's record ([`ConfigStore::forget_other_copies`]).
    ///
    /// The library id comes from another device (pairing): it must be a
    /// UUID written the canonical way, so that it cannot name a path
    /// anywhere else.
    pub(crate) fn library_db_path(&self, library_id: &str, device: DeviceId) -> AppResult<PathBuf> {
        let canonical = uuid::Uuid::parse_str(library_id)
            .ok()
            .map(|id| id.to_string())
            .filter(|id| id == library_id)
            .ok_or_else(|| AppError::new(format!("not a library id: {library_id:?}")))?;
        let relative = Path::new("libraries")
            .join(canonical)
            .join(device.to_string())
            .join("catalog.db");
        Ok(match self.db_path.parent() {
            Some(parent) => parent.join(relative),
            None => relative,
        })
    }

    /// Forget the other records of `library_id` than `keep` (copies from a
    /// previous membership), and delete their folders as far as possible:
    /// a file still open elsewhere may stay behind, harmlessly.
    pub(crate) async fn forget_other_copies(&self, library_id: &str, keep: u64) -> AppResult<()> {
        let others: Vec<LibraryInfo> = self
            .libraries()
            .await?
            .into_iter()
            .filter(|library| library.library_id == library_id && library.id != keep)
            .collect();
        let kept = self
            .libraries()
            .await?
            .into_iter()
            .find(|library| library.id == keep)
            .map(|library| library.db_path);
        for library in others {
            self.write("DELETE FROM libraries WHERE id = ?1", [library.id as i64])
                .await?;
            remove_copy(&library.db_path, kept.as_deref());
        }
        Ok(())
    }

    /// Forget the library on this device: its records and the active
    /// choice, so that the next start enters setup. Nothing on disk is
    /// deleted (the catalog file, the audio files and their rows stay).
    pub(crate) async fn forget_library(&self, library_id: &str) -> AppResult<()> {
        self.write(
            "DELETE FROM libraries WHERE library_id = ?1",
            params![library_id],
        )
        .await?;
        self.write(
            "DELETE FROM config_store_meta WHERE key = 'active_library_id'",
            (),
        )
        .await?;
        self.set_covers_wanted(library_id, false).await?;
        Ok(())
    }

    /// Whether the library was joined and its covers are not requested yet
    /// (a library being created never has this). Kept across restarts, so
    /// that quitting before the first sync does not lose the request.
    pub(crate) async fn covers_wanted(&self, library_id: &str) -> AppResult<bool> {
        Ok(self.meta(&covers_wanted_key(library_id)).await?.is_some())
    }

    pub(crate) async fn set_covers_wanted(&self, library_id: &str, wanted: bool) -> AppResult<()> {
        let key = covers_wanted_key(library_id);
        if wanted {
            return self.set_meta(&key, "1").await;
        }
        self.write("DELETE FROM config_store_meta WHERE key = ?1", [key])
            .await?;
        Ok(())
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
        let db_path_text = tape_storage::stored_text(&self.root, &db_path)
            .map_err(|error| AppError::new(error.to_string()))?;
        let library_id = input
            .library_id
            .unwrap_or_else(|| uuid::Uuid::new_v4().to_string());
        eprintln!(
            "[tape-app] adding library record name={} db={}",
            name,
            db_path.display()
        );
        self.write(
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
    /// key is the device's identity on the network.
    ///
    /// Generated the first time. The store also keeps a fingerprint of
    /// `machine_id` (an identifier the operating system gives this
    /// machine): when the data directory turns up on another machine
    /// (copied, or restored there by a phone backup), the fingerprint no
    /// longer matches and a new key is generated, so two machines never
    /// share an identity. The libraries are forgotten too: their copies
    /// carry the other machine's device ids, under which this one must
    /// never write. It is a member of nothing until it is paired again
    /// (ADR 0001, "Device id").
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
                 this machine becomes device {} and joins its libraries again",
                previous.peer_id(),
                identity.peer_id()
            );
            self.write("DELETE FROM libraries", ()).await?;
            self.write(
                "DELETE FROM config_store_meta WHERE key = 'active_library_id'",
                (),
            )
            .await?;
        }
        self.set_meta("device_key", &hex_encode(identity.pkcs8()))
            .await?;
        self.set_meta("machine_fingerprint", &fingerprint).await?;
        Ok(identity)
    }

    /// Prefer a fresh native name; persist only as a fallback when unavailable.
    pub(crate) async fn device_name(&self, current: &str) -> AppResult<String> {
        let saved = self.meta("device_name").await?;
        let name = tape_device_name::nonempty(current.to_owned())
            .or_else(|| saved.clone().and_then(tape_device_name::nonempty))
            .unwrap_or_else(|| format!("tape-{}", &uuid::Uuid::new_v4().to_string()[..8]));
        if saved.as_deref() != Some(name.as_str()) {
            self.set_meta("device_name", &name).await?;
        }
        Ok(name)
    }

    pub(crate) async fn notification_preferences(
        &self,
    ) -> AppResult<crate::NotificationPreferences> {
        Ok(
            match self.meta("notification_preferences").await?.as_deref() {
                Some("00") => crate::NotificationPreferences {
                    download_errors: false,
                    now_playing: false,
                },
                Some("01") => crate::NotificationPreferences {
                    download_errors: false,
                    now_playing: true,
                },
                Some("11") => crate::NotificationPreferences {
                    download_errors: true,
                    now_playing: true,
                },
                _ => crate::NotificationPreferences::default(),
            },
        )
    }
    pub(crate) async fn set_notification_preferences(
        &self,
        preferences: crate::NotificationPreferences,
    ) -> AppResult<()> {
        self.set_meta(
            "notification_preferences",
            &format!(
                "{}{}",
                u8::from(preferences.download_errors),
                u8::from(preferences.now_playing)
            ),
        )
        .await
    }

    /// Last known addresses of other devices, the most recent first.
    pub(crate) async fn peer_addresses(&self) -> AppResult<HashMap<PeerId, Vec<SocketAddr>>> {
        let connection = self.connection.lock().await;
        let mut rows = connection
            .query(
                "SELECT peer, address FROM peer_addresses ORDER BY peer, rank",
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

    /// A peer's addresses, the most likely first, as kept in memory by
    /// `AppPeers`: replaces the stored ones.
    pub(crate) async fn set_peer_addresses(
        &self,
        peer: &PeerId,
        addresses: &[SocketAddr],
    ) -> AppResult<()> {
        let connection = self.connection.lock().await;
        let transaction = connection.unchecked_transaction().await?;
        transaction
            .execute(
                "DELETE FROM peer_addresses WHERE peer = ?1",
                [peer.0.as_str()],
            )
            .await?;
        for (rank, address) in addresses.iter().enumerate() {
            transaction
                .execute(
                    "INSERT INTO peer_addresses (peer, rank, address) VALUES (?1, ?2, ?3)",
                    params![peer.0.as_str(), rank as i64, address.to_string()],
                )
                .await?;
        }
        transaction.commit().await?;
        Ok(())
    }

    async fn meta(&self, key: &str) -> AppResult<Option<String>> {
        let connection = self.connection.lock().await;
        let mut rows = connection
            .query("SELECT value FROM config_store_meta WHERE key = ?1", [key])
            .await?;
        match rows.next().await? {
            Some(row) => Ok(Some(row.get(0)?)),
            None => Ok(None),
        }
    }

    async fn set_meta(&self, key: &str, value: &str) -> AppResult<()> {
        self.write(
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
        self.write(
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
        let connection = self.connection.lock().await;
        let mut rows = connection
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

        rows.next()
            .await?
            .map(|row| library_info_from_row(&self.root, row))
            .transpose()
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

async fn initialize_config_store(connection: &turso::Connection) -> AppResult<()> {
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
                rank INTEGER NOT NULL,
                address TEXT NOT NULL,
                PRIMARY KEY (peer, rank)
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

const CONFIG_SCHEMA_VERSION: &str = "4";

/// A hash of the machine id, so that the raw identifier is not stored.
fn covers_wanted_key(library_id: &str) -> String {
    format!("covers_wanted:{library_id}")
}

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

fn library_info_from_row(root: &Path, row: turso::Row) -> AppResult<LibraryInfo> {
    let id: i64 = row.get(0)?;
    let name = row.get(1)?;
    let db_path = root.join(row.get::<String>(2)?);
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

/// Delete a library's copy at `db_path`: its whole folder if it is a
/// membership folder of its own (`<library id>/<device id>/`, holding
/// nothing of `kept`); otherwise only the database and its journals.
pub(crate) fn remove_copy(db_path: &Path, kept: Option<&Path>) {
    let report = |what: &Path, result: std::io::Result<()>| match result {
        Ok(()) => eprintln!("[tape-app] deleted the previous copy {}", what.display()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        Err(error) => eprintln!(
            "[tape-app] could not delete the previous copy {}: {error}",
            what.display()
        ),
    };
    let folder = db_path.parent();
    let own_folder = folder.is_some_and(|folder| {
        let named_by_device = folder
            .file_name()
            .and_then(|name| name.to_str())
            .is_some_and(|name| name.len() == 16 && name.bytes().all(|b| b.is_ascii_hexdigit()));
        named_by_device && kept.is_none_or(|kept| !kept.starts_with(folder))
    });
    match folder {
        Some(folder) if own_folder => report(folder, std::fs::remove_dir_all(folder)),
        _ => {
            for suffix in ["", "-wal", "-shm"] {
                let mut name = db_path.as_os_str().to_os_string();
                name.push(suffix);
                let file = PathBuf::from(name);
                report(&file, std::fs::remove_file(&file));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{ConfigStore, CreateLibraryInput, PeerId, SocketAddr, params};
    use tape_core::ops::DeviceId;

    async fn library(store: &ConfigStore, id: &str, device: u64) -> super::LibraryInfo {
        store
            .create(CreateLibraryInput {
                name: "Music".to_owned(),
                db_path: Some(store.library_db_path(id, DeviceId(device)).unwrap()),
                files_path: None,
                library_id: Some(id.to_owned()),
            })
            .await
            .unwrap()
    }

    const ID: &str = "0b5b9d1e-6f2c-4a57-9a1e-3c7b2d8f4e10";

    async fn raw_db_path(store: &ConfigStore) -> String {
        let connection = store.connection.lock().await;
        let mut rows = connection
            .query("SELECT db_path FROM libraries", ())
            .await
            .unwrap();
        rows.next().await.unwrap().unwrap().get(0).unwrap()
    }

    #[tokio::test]
    async fn a_library_record_follows_the_data_folder_when_it_moves() {
        let tempdir = tempfile::tempdir().unwrap();
        let old = tempdir.path().join("old");
        let new = tempdir.path().join("new");
        let store = ConfigStore::open(old.join("device.db")).await.unwrap();
        let created = library(&store, ID, 1).await;
        std::fs::write(&created.db_path, b"catalog").unwrap();
        assert_eq!(
            raw_db_path(&store).await,
            format!("libraries/{ID}/0000000000000001/catalog.db")
        );
        drop(store);
        std::fs::rename(&old, &new).unwrap();

        let store = ConfigStore::open(new.join("device.db")).await.unwrap();
        let active = store.active_library().await.unwrap().unwrap();
        assert_eq!(
            active.db_path,
            new.join(format!("libraries/{ID}/0000000000000001/catalog.db"))
        );
    }

    #[tokio::test]
    async fn an_absolute_path_inside_the_root_becomes_relative_at_open() {
        let tempdir = tempfile::tempdir().unwrap();
        let db_path = tempdir.path().join("device.db");
        let store = ConfigStore::open(db_path.clone()).await.unwrap();
        let inside = store.library_db_path(ID, DeviceId(1)).unwrap();
        std::fs::create_dir_all(inside.parent().unwrap()).unwrap();
        std::fs::write(&inside, b"catalog").unwrap();
        let elsewhere = tempfile::tempdir().unwrap();
        let outside = elsewhere.path().join("catalog.db");
        std::fs::write(&outside, b"catalog").unwrap();
        for (path, name) in [(&inside, "inside"), (&outside, "outside")] {
            store
                .write(
                    "INSERT INTO libraries (name, db_path, created_at_ms, library_id) \
                     VALUES (?1, ?2, 0, ?3)",
                    params![name, path.to_str().unwrap(), ID],
                )
                .await
                .unwrap();
        }
        drop(store);

        let store = ConfigStore::open(db_path).await.unwrap();
        let connection = store.connection.lock().await;
        let mut rows = connection
            .query("SELECT db_path FROM libraries ORDER BY id", ())
            .await
            .unwrap();
        let mut stored = Vec::new();
        while let Some(row) = rows.next().await.unwrap() {
            stored.push(row.get::<String>(0).unwrap());
        }
        assert_eq!(
            stored,
            [
                format!("libraries/{ID}/0000000000000001/catalog.db"),
                outside.to_str().unwrap().to_owned()
            ]
        );
    }

    #[tokio::test]
    async fn a_library_whose_database_is_missing_is_forgotten_at_open() {
        let tempdir = tempfile::tempdir().unwrap();
        let db_path = tempdir.path().join("device.db");
        let store = ConfigStore::open(db_path.clone()).await.unwrap();
        library(&store, ID, 1).await;
        store.set_covers_wanted(ID, true).await.unwrap();
        assert!(store.active_library().await.unwrap().is_some());
        drop(store);

        let store = ConfigStore::open(db_path).await.unwrap();
        assert!(store.libraries().await.unwrap().is_empty());
        assert!(store.active_library().await.unwrap().is_none());
        assert!(!store.covers_wanted(ID).await.unwrap());
    }

    #[tokio::test]
    async fn a_data_directory_copied_to_another_machine_is_a_member_of_nothing() {
        // ADR 0001, "Device id": its libraries carry the other
        // machine's device ids, which this one must never write under.
        let tempdir = tempfile::tempdir().unwrap();
        let store = ConfigStore::open(tempdir.path().join("device.db"))
            .await
            .unwrap();
        let first = store.device_identity("machine A").await.unwrap();
        library(&store, ID, 1).await;
        // Same machine: same key, same libraries.
        assert_eq!(
            store.device_identity("machine A").await.unwrap().key(),
            first.key()
        );
        assert!(store.active_library().await.unwrap().is_some());
        // Another machine: a new key, and no library to open.
        let second = store.device_identity("machine B").await.unwrap();
        assert_ne!(second.key(), first.key());
        assert!(store.libraries().await.unwrap().is_empty());
        assert!(store.active_library().await.unwrap().is_none());
    }

    #[test]
    fn a_library_id_from_another_device_cannot_name_another_path() {
        let runtime = tokio::runtime::Runtime::new().unwrap();
        let tempdir = tempfile::tempdir().unwrap();
        let store = runtime
            .block_on(ConfigStore::open(tempdir.path().join("device.db")))
            .unwrap();
        let path = store.library_db_path(ID, DeviceId(0xab)).unwrap();
        assert_eq!(
            path,
            tempdir
                .path()
                .join("libraries")
                .join(ID)
                .join("00000000000000ab")
                .join("catalog.db")
        );
        for hostile in [
            "/etc",
            "../../x",
            "",
            "lib",
            &ID.to_uppercase(),
            &format!("{ID}/.."),
        ] {
            assert!(
                store.library_db_path(hostile, DeviceId(1)).is_err(),
                "{hostile:?}"
            );
        }
    }

    #[tokio::test]
    async fn joining_again_keeps_one_record_and_drops_the_old_copy() {
        let tempdir = tempfile::tempdir().unwrap();
        let store = ConfigStore::open(tempdir.path().join("device.db"))
            .await
            .unwrap();
        let old = library(&store, ID, 1).await;
        let old_folder = old.db_path.parent().unwrap().to_owned();
        std::fs::create_dir_all(&old_folder).unwrap();
        std::fs::write(&old.db_path, b"old copy").unwrap();
        let new = library(&store, ID, 2).await;
        // Both records exist until the new copy is ready.
        assert_eq!(store.libraries().await.unwrap().len(), 2);
        store.forget_other_copies(ID, new.id).await.unwrap();
        let libraries = store.libraries().await.unwrap();
        assert_eq!(
            libraries.iter().map(|l| l.id).collect::<Vec<_>>(),
            vec![new.id]
        );
        assert_eq!(store.active_library().await.unwrap().unwrap().id, new.id);
        assert!(!old_folder.exists());
    }

    #[tokio::test]
    async fn an_old_copy_in_a_parent_folder_goes_without_the_new_one() {
        // A copy from the older layout, `libraries/<id>/catalog.db`: the new
        // membership folder is inside its folder.
        let tempdir = tempfile::tempdir().unwrap();
        let store = ConfigStore::open(tempdir.path().join("device.db"))
            .await
            .unwrap();
        let old_path = tempdir.path().join("libraries").join(ID).join("catalog.db");
        std::fs::create_dir_all(old_path.parent().unwrap()).unwrap();
        std::fs::write(&old_path, b"old copy").unwrap();
        std::fs::write(old_path.with_file_name("catalog.db-wal"), b"journal").unwrap();
        store
            .create(CreateLibraryInput {
                name: "Music".to_owned(),
                db_path: Some(old_path.clone()),
                files_path: None,
                library_id: Some(ID.to_owned()),
            })
            .await
            .unwrap();
        let new = library(&store, ID, 2).await;
        std::fs::create_dir_all(new.db_path.parent().unwrap()).unwrap();
        std::fs::write(&new.db_path, b"new copy").unwrap();
        store.forget_other_copies(ID, new.id).await.unwrap();
        assert!(!old_path.exists());
        assert!(!old_path.with_file_name("catalog.db-wal").exists());
        assert_eq!(std::fs::read(&new.db_path).unwrap(), b"new copy");
    }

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
    async fn addresses_are_kept_in_the_order_given() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.db");
        let store = ConfigStore::open(path.clone()).await.unwrap();
        let peer = PeerId::from("00000000000000aa");
        let other = PeerId::from("00000000000000bb");
        let address = |last: u8| SocketAddr::from(([192, 168, 1, last], 47474));
        store
            .set_peer_addresses(&peer, &[address(3), address(1), address(2)])
            .await
            .unwrap();
        store
            .set_peer_addresses(&other, &[address(9)])
            .await
            .unwrap();
        // Replaced, not merged; other peers untouched.
        store
            .set_peer_addresses(&peer, &[address(2), address(3)])
            .await
            .unwrap();
        drop(store);
        let store = ConfigStore::open(path).await.unwrap();
        let stored = store.peer_addresses().await.unwrap();
        assert_eq!(stored[&peer], [address(2), address(3)]);
        assert_eq!(stored[&other], [address(9)]);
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
