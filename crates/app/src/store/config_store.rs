use std::path::{Path, PathBuf};

use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use tape_core::ops::DeviceId;

use std::collections::HashMap;
use std::net::SocketAddr;

use tape_network::PeerId;
use tape_network::identity::Identity;
use turso::{IntoParams, params};

use super::LibraryInfo;
use crate::{AppError, AppResult};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CreateLibraryInput {
    pub name: String,
    pub db_path: PathBuf,
    /// The library's id on every device: drawn by the caller for a new
    /// library, the inviter's for a library joined with a pairing code.
    pub library_id: String,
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
            log::info!(
                "config store database does not exist, creating {}",
                db_path.display()
            );
        }

        let path = db_path
            .to_str()
            .ok_or_else(|| AppError::Failed("the config store path is not UTF-8".to_owned()))?;
        let database = turso::Builder::new_local(path).build().await?;
        let connection = database.connect()?;
        // Another connection may be reading or writing (an app closing in
        // the same process, a test): wait for it rather than fail at once.
        connection.busy_timeout(std::time::Duration::from_secs(5))?;
        initialize_config_store(&connection).await?;

        if !db_existed {
            log::info!("config store database created {}", db_path.display());
        }

        let connection = Arc::new(tokio::sync::Mutex::new(connection));
        let root = db_path.parent().map(Path::to_owned).unwrap_or_default();
        let files = tape_storage::Storage::new(Arc::clone(&connection), root.clone()).await?;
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
            log::warn!(
                "forgetting library record {}: no database at {}",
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
        }
        Ok(())
    }

    /// A write statement, alone.
    async fn write(&self, sql: &str, params: impl IntoParams) -> AppResult<u64> {
        Ok(self.connection.lock().await.execute(sql, params).await?)
    }

    /// Libraries for a query returning the libraries' columns.
    async fn query_libraries(
        &self,
        sql: &str,
        params: impl IntoParams,
    ) -> AppResult<Vec<LibraryInfo>> {
        let connection = self.connection.lock().await;
        let mut rows = connection.query(sql, params).await?;
        let mut libraries = Vec::new();
        while let Some(row) = rows.next().await? {
            libraries.push(library_info_from_row(&self.root, row)?);
        }
        Ok(libraries)
    }

    pub async fn libraries(&self) -> AppResult<Vec<LibraryInfo>> {
        self.query_libraries(
            r#"
            SELECT id, name, db_path, created_at_ms, last_synced_ms, library_id
            FROM libraries
            ORDER BY created_at_ms ASC, id ASC
            "#,
            (),
        )
        .await
    }

    pub async fn active_library(&self) -> AppResult<Option<LibraryInfo>> {
        if let Some(library) = self
            .query_libraries(
                r#"
                SELECT libraries.id, libraries.name, libraries.db_path, libraries.created_at_ms, libraries.last_synced_ms, libraries.library_id
                FROM libraries
                JOIN config_store_meta ON config_store_meta.key = 'active_library_id'
                    AND config_store_meta.value = CAST(libraries.id AS TEXT)
                LIMIT 1
                "#,
                (),
            )
            .await?
            .into_iter()
            .next()
        {
            return Ok(Some(library));
        }

        let libraries = self.libraries().await?;
        if libraries.len() == 1 {
            let library = libraries[0].clone();
            log::warn!(
                "config store has one library and no active library; selecting library_id={}",
                library.id
            );
            self.set_active_library(library.id).await?;
            return Ok(Some(library));
        }

        if !libraries.is_empty() {
            log::warn!(
                "config store has {} libraries but no active library",
                libraries.len()
            );
        }

        Ok(None)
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
            .ok_or_else(|| AppError::Invalid(format!("not a library id: {library_id:?}")))?;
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
        let libraries = self.libraries().await?;
        let kept = libraries
            .iter()
            .find(|library| library.id == keep)
            .map(|library| library.db_path.as_path());
        for library in libraries
            .iter()
            .filter(|library| library.library_id == library_id && library.id != keep)
        {
            self.write("DELETE FROM libraries WHERE id = ?1", [library.id as i64])
                .await?;
            remove_copy(&library.db_path, kept);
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
        self.clear_active_library().await?;
        Ok(())
    }

    pub async fn create(&self, input: CreateLibraryInput) -> AppResult<LibraryInfo> {
        let CreateLibraryInput {
            name,
            db_path,
            library_id,
        } = input;
        let name = name.trim().to_owned();
        if name.is_empty() {
            return Err(AppError::Invalid("library name is required".to_owned()));
        }

        if let Some(parent) = db_path.parent() {
            std::fs::create_dir_all(parent).map_err(|error| {
                AppError::Failed(format!(
                    "failed to create library directory {}: {error}",
                    parent.display()
                ))
            })?;
        }

        let now = system_time_to_ms(SystemTime::now())?;
        let db_path_text = tape_storage::stored_text(&self.root, &db_path)?;
        log::info!(
            "adding library record name={} db={}",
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
            .ok_or_else(|| {
                AppError::Failed("created library record could not be loaded".to_owned())
            })?;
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
        let identity = Identity::generate().map_err(|error| AppError::Failed(error.to_string()))?;
        if let Some(previous) = stored {
            log::warn!(
                "this data directory was used on another machine as device {}; \
                 this machine becomes device {} and joins its libraries again",
                previous.peer_id(),
                identity.peer_id()
            );
            self.write("DELETE FROM libraries", ()).await?;
            self.clear_active_library().await?;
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
        let default = crate::NotificationPreferences::default();
        let (download_errors, now_playing) =
            match self.meta("notification_preferences").await?.as_deref() {
                Some("00") => (false, false),
                Some("01") => (false, true),
                Some("11") => (true, true),
                // Never set, "10", or anything unexpected.
                _ => (default.download_errors, default.now_playing),
            };
        Ok(crate::NotificationPreferences {
            download_errors,
            now_playing,
        })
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

    /// What this device remembers of a tag selection's listing view
    /// (`catalog_state::selection_key`); all `None` for one never seen.
    pub(crate) async fn listing_view(&self, selection: &str) -> AppResult<ListingView> {
        let connection = self.connection.lock().await;
        let mut rows = connection
            .query(
                "SELECT shown, track_sort, album_sort FROM listing_views WHERE selection = ?1",
                [selection],
            )
            .await?;
        match rows.next().await? {
            Some(row) => Ok(ListingView {
                shown: row.get(0)?,
                track_sort: row.get(1)?,
                album_sort: row.get(2)?,
            }),
            None => Ok(ListingView::default()),
        }
    }

    pub(crate) async fn set_listing_view(
        &self,
        selection: &str,
        column: ListingViewColumn,
        value: &str,
    ) -> AppResult<()> {
        let column = column.name();
        self.write(
            &format!(
                "INSERT INTO listing_views (selection, {column}) VALUES (?1, ?2) \
                 ON CONFLICT(selection) DO UPDATE SET {column} = excluded.{column}"
            ),
            [selection, value],
        )
        .await?;
        Ok(())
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

    async fn clear_active_library(&self) -> AppResult<()> {
        self.write(
            "DELETE FROM config_store_meta WHERE key = 'active_library_id'",
            (),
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
        Ok(self
            .query_libraries(
                r#"
                SELECT id, name, db_path, created_at_ms, last_synced_ms, library_id
                FROM libraries
                WHERE db_path = ?1
                LIMIT 1
                "#,
                params![db_path],
            )
            .await?
            .into_iter()
            .next())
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
        log::info!(
            "config store directory does not exist, creating {}",
            parent.display()
        );
    }

    std::fs::create_dir_all(parent).map_err(|error| {
        AppError::Failed(format!(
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
    connection
        .execute(
            r#"
            CREATE TABLE IF NOT EXISTS listing_views (
                selection TEXT PRIMARY KEY,
                shown TEXT,
                track_sort TEXT,
                album_sort TEXT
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
        return Err(AppError::Failed(format!(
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

/// A row of `listing_views`, as text; `None` is never set.
#[derive(Debug, Default)]
pub(crate) struct ListingView {
    pub(crate) shown: Option<String>,
    pub(crate) track_sort: Option<String>,
    pub(crate) album_sort: Option<String>,
}

/// The columns of `listing_views` that are written.
#[derive(Debug, Clone, Copy)]
pub(crate) enum ListingViewColumn {
    Shown,
    TrackSort,
    AlbumSort,
}

impl ListingViewColumn {
    fn name(self) -> &'static str {
        match self {
            Self::Shown => "shown",
            Self::TrackSort => "track_sort",
            Self::AlbumSort => "album_sort",
        }
    }
}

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

fn library_info_from_row(root: &Path, row: turso::Row) -> AppResult<LibraryInfo> {
    let id: i64 = row.get(0)?;
    let name = row.get(1)?;
    let db_path = root.join(row.get::<String>(2)?);
    let created_at_ms = row.get(3)?;
    let last_synced_ms = row.get::<Option<i64>>(4)?;
    let library_id = row.get(5)?;

    Ok(LibraryInfo {
        id: u64::try_from(id).map_err(|_| AppError::Failed("library id is negative".to_owned()))?,
        library_id,
        name,
        created_at: system_time_from_ms(created_at_ms)?,
        db_path,
        last_synced: last_synced_ms.map(system_time_from_ms).transpose()?,
    })
}

fn system_time_to_ms(time: SystemTime) -> AppResult<i64> {
    let duration = time.duration_since(UNIX_EPOCH).map_err(|error| {
        AppError::Failed(format!("system time is before the Unix epoch: {error}"))
    })?;
    i64::try_from(duration.as_millis())
        .map_err(|_| AppError::Failed("timestamp is too large".to_owned()))
}

fn system_time_from_ms(timestamp_ms: i64) -> AppResult<SystemTime> {
    let timestamp_ms = u64::try_from(timestamp_ms)
        .map_err(|_| AppError::Failed("timestamp is negative".to_owned()))?;
    Ok(UNIX_EPOCH + Duration::from_millis(timestamp_ms))
}

/// Delete a library's copy at `db_path`: its whole folder if it is a
/// membership folder of its own (`<library id>/<device id>/`, holding
/// nothing of `kept`); otherwise only the database and its journals.
pub(crate) fn remove_copy(db_path: &Path, kept: Option<&Path>) {
    let report = |what: &Path, result: std::io::Result<()>| match result {
        Ok(()) => log::info!("deleted the previous copy {}", what.display()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        Err(error) => log::warn!(
            "could not delete the previous copy {}: {error}",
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
mod tests;
