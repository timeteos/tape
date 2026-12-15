use std::path::{Path, PathBuf};

use std::time::{Duration, SystemTime, UNIX_EPOCH};
use tape_core::{LibraryId, ops::DeviceId};

use std::collections::HashMap;
use std::net::SocketAddr;

use tape_network::PeerId;
use tape_network::identity::Identity;
use tape_storage::schema::{ConfigEntry, LibraryRow, PeerAddress};
use toasty::Db;

use super::LibraryInfo;
use crate::{AppError, AppResult, DeviceSettings};

const ACTIVE_LIBRARY_KEY: &str = "active_library_id";
const DEVICE_SETTINGS_KEY: &str = "device_settings";
const TELEMETRY_ID_KEY: &str = "telemetry_install_id";
const PEER_LAST_SYNCED_PREFIX: &str = "peer_last_synced:";

fn peer_last_synced_key(library_id: &LibraryId) -> String {
    format!("{PEER_LAST_SYNCED_PREFIX}{}", library_id.0)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CreateLibraryInput {
    pub name: String,
    pub db_path: PathBuf,
    /// The library's id on every device: drawn by the caller for a new
    /// library, the inviter's for a library joined with a pairing code.
    pub library_id: LibraryId,
}

#[derive(Clone)]
pub(crate) struct ConfigStore {
    pub db_path: PathBuf,
    /// The data root: the folder of the device database. A path inside it
    /// is stored relative to it (see `tape_storage`).
    root: PathBuf,
    /// Which files this device has (ADR 0003): a table of this database.
    pub(crate) files: tape_storage::Storage,
}

impl ConfigStore {
    #[cfg(test)]
    pub(crate) async fn open(db_path: PathBuf) -> AppResult<Self> {
        let files_path = db_path
            .parent()
            .map(|parent| parent.join("files"))
            .unwrap_or_else(|| PathBuf::from("files"));
        Self::open_with_files(db_path, files_path).await
    }

    pub(crate) async fn open_with_files(db_path: PathBuf, files_path: PathBuf) -> AppResult<Self> {
        create_parent_dir(&db_path)?;
        let files = tape_storage::Storage::open(&db_path, &files_path).await?;
        let root = db_path.parent().map(Path::to_owned).unwrap_or_default();
        let store = Self {
            db_path,
            root,
            files,
        };
        store.forget_dead_libraries().await?;
        Ok(store)
    }

    fn db(&self) -> Db {
        self.files.database().clone()
    }

    /// Forget records left by a creation or join that did not finish.
    async fn forget_dead_libraries(&self) -> AppResult<()> {
        let mut db = self.db();
        for library in self.libraries().await? {
            if library.db_path.exists() {
                continue;
            }
            log::warn!(
                "forgetting library record {}: no database at {}",
                library.library_id.0,
                library.db_path.display()
            );
            let mut tx = db.transaction().await?;
            LibraryRow::filter_by_id(library.id as i64)
                .delete()
                .exec(&mut tx)
                .await?;
            let fields = ConfigEntry::fields();
            ConfigEntry::filter(
                fields
                    .key()
                    .eq(ACTIVE_LIBRARY_KEY)
                    .and(fields.value().eq(library.id.to_string())),
            )
            .delete()
            .exec(&mut tx)
            .await?;
            tx.commit().await?;
        }
        Ok(())
    }

    pub async fn libraries(&self) -> AppResult<Vec<LibraryInfo>> {
        let fields = LibraryRow::fields();
        LibraryRow::all()
            .order_by((fields.created_at_ms().asc(), fields.id().asc()))
            .exec(&mut self.db())
            .await?
            .into_iter()
            .map(|row| library_info(&self.root, row))
            .collect()
    }

    pub async fn active_library(&self) -> AppResult<Option<LibraryInfo>> {
        if let Some(id) = self
            .meta(ACTIVE_LIBRARY_KEY)
            .await?
            .and_then(|value| value.parse::<i64>().ok())
            && let Some(row) = LibraryRow::filter_by_id(id)
                .first()
                .exec(&mut self.db())
                .await?
        {
            return Ok(Some(library_info(&self.root, row)?));
        }
        // A library recorded but never made active (a join interrupted
        // before its first sync was done) is not opened.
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
    pub(crate) fn library_db_path(
        &self,
        library_id: &LibraryId,
        device: DeviceId,
    ) -> AppResult<PathBuf> {
        let canonical = uuid::Uuid::parse_str(&library_id.0)
            .ok()
            .map(|id| id.to_string())
            .filter(|id| id == &library_id.0)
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
    pub(crate) async fn forget_other_copies(
        &self,
        library_id: &LibraryId,
        keep: u64,
    ) -> AppResult<()> {
        let libraries = self.libraries().await?;
        let kept = libraries
            .iter()
            .find(|library| library.id == keep)
            .map(|library| library.db_path.as_path());
        for library in libraries
            .iter()
            .filter(|library| &library.library_id == library_id && library.id != keep)
        {
            LibraryRow::filter_by_id(library.id as i64)
                .delete()
                .exec(&mut self.db())
                .await?;
            remove_copy(&library.db_path, kept);
        }
        Ok(())
    }

    /// Forget the library on this device: its records and the active
    /// choice, so that the next start enters onboarding. Nothing on disk is
    /// deleted (the catalog file, the audio files and their rows stay).
    pub(crate) async fn forget_library(&self, library_id: &LibraryId) -> AppResult<()> {
        let mut db = self.db();
        let mut tx = db.transaction().await?;
        LibraryRow::filter(LibraryRow::fields().library_id().eq(&library_id.0))
            .delete()
            .exec(&mut tx)
            .await?;
        ConfigEntry::filter_by_key(ACTIVE_LIBRARY_KEY)
            .delete()
            .exec(&mut tx)
            .await?;
        ConfigEntry::filter_by_key(peer_last_synced_key(library_id))
            .delete()
            .exec(&mut tx)
            .await?;
        tx.commit().await?;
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
        let mut db = self.db();
        let mut tx = db.transaction().await?;
        let row = LibraryRow::upsert_by_db_path(db_path_text)
            .name(name)
            .library_id(library_id.0)
            .on_create(|create| create.created_at_ms(now))
            .exec(&mut tx)
            .await?;
        let library = library_info(&self.root, row)?;
        tx.commit().await?;
        Ok(library)
    }

    /// Open this library at the next start. [`ConfigStore::create`] only
    /// records it: a library joined is active once its first sync is done.
    pub(crate) async fn set_active_library(&self, library_id: u64) -> AppResult<()> {
        self.set_meta(ACTIVE_LIBRARY_KEY, &library_id.to_string())
            .await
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
            LibraryRow::all().delete().exec(&mut self.db()).await?;
            ConfigEntry::filter_by_key(ACTIVE_LIBRARY_KEY)
                .delete()
                .exec(&mut self.db())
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

    pub(crate) async fn device_settings(&self) -> DeviceSettings {
        self.meta(DEVICE_SETTINGS_KEY)
            .await
            .inspect_err(|error| log::warn!("cannot read device settings: {error}"))
            .ok()
            .flatten()
            .map(|value| DeviceSettings::decode(&value))
            .unwrap_or_default()
    }

    pub(crate) async fn set_device_settings(&self, settings: &DeviceSettings) -> AppResult<()> {
        let json = settings
            .encode()
            .map_err(|error| AppError::Failed(format!("cannot encode device settings: {error}")))?;
        self.set_meta(DEVICE_SETTINGS_KEY, &json).await
    }

    /// The random id this device's telemetry pings carry, drawn the first
    /// time it is asked for.
    pub(crate) async fn telemetry_install_id(&self) -> AppResult<String> {
        if let Some(id) = self.meta(TELEMETRY_ID_KEY).await? {
            return Ok(id);
        }
        let id = uuid::Uuid::new_v4().to_string();
        self.set_meta(TELEMETRY_ID_KEY, &id).await?;
        Ok(id)
    }

    /// Last known addresses of other devices, the most recent first.
    pub(crate) async fn peer_addresses(&self) -> AppResult<HashMap<PeerId, Vec<SocketAddr>>> {
        let fields = PeerAddress::fields();
        let rows = PeerAddress::all()
            .order_by((fields.peer().asc(), fields.rank().asc()))
            .exec(&mut self.db())
            .await?;
        let mut addresses: HashMap<PeerId, Vec<SocketAddr>> = HashMap::new();
        for row in rows {
            if let Ok(address) = row.address.parse() {
                addresses.entry(PeerId(row.peer)).or_default().push(address);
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
        let mut db = self.db();
        let mut tx = db.transaction().await?;
        PeerAddress::filter(PeerAddress::fields().peer().eq(&peer.0))
            .delete()
            .exec(&mut tx)
            .await?;
        for (rank, address) in addresses.iter().enumerate() {
            PeerAddress::create()
                .peer(&peer.0)
                .rank(rank as i64)
                .address(address.to_string())
                .exec(&mut tx)
                .await?;
        }
        tx.commit().await?;
        Ok(())
    }

    /// Last successful sync timestamp (ms since Unix epoch) per peer for this library.
    pub(crate) async fn peer_last_synced(&self, library_id: &LibraryId) -> HashMap<PeerId, u64> {
        let key = peer_last_synced_key(library_id);
        let Some(raw) = self
            .meta(&key)
            .await
            .inspect_err(|error| log::warn!("cannot read peer last synced times: {error}"))
            .ok()
            .flatten()
        else {
            return HashMap::new();
        };
        serde_json::from_str::<HashMap<String, u64>>(&raw)
            .inspect_err(|error| log::warn!("cannot decode peer last synced times: {error}"))
            .unwrap_or_default()
            .into_iter()
            .map(|(peer, at_ms)| (PeerId(peer), at_ms))
            .collect()
    }

    pub(crate) async fn set_peer_last_synced(
        &self,
        library_id: &LibraryId,
        last_synced: &HashMap<PeerId, u64>,
    ) -> AppResult<()> {
        let map: HashMap<&str, u64> = last_synced
            .iter()
            .map(|(peer, &at_ms)| (peer.0.as_str(), at_ms))
            .collect();
        let json = serde_json::to_string(&map).map_err(|error| {
            AppError::Failed(format!("cannot encode peer last synced times: {error}"))
        })?;
        self.set_meta(&peer_last_synced_key(library_id), &json)
            .await
    }

    pub(crate) async fn record_peer_synced(
        &self,
        library_id: &LibraryId,
        peer: &PeerId,
        at_ms: u64,
    ) -> AppResult<()> {
        let mut map = self.peer_last_synced(library_id).await;
        map.insert(peer.clone(), at_ms);
        self.set_peer_last_synced(library_id, &map).await
    }

    async fn meta(&self, key: &str) -> AppResult<Option<String>> {
        Ok(ConfigEntry::filter_by_key(key)
            .first()
            .exec(&mut self.db())
            .await?
            .map(|row| row.value))
    }

    async fn set_meta(&self, key: &str, value: &str) -> AppResult<()> {
        ConfigEntry::upsert_by_key(key)
            .value(value)
            .exec(&mut self.db())
            .await?;
        Ok(())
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

fn library_info(root: &Path, row: LibraryRow) -> AppResult<LibraryInfo> {
    Ok(LibraryInfo {
        id: u64::try_from(row.id)
            .map_err(|_| AppError::Failed("library id is negative".to_owned()))?,
        library_id: LibraryId(row.library_id),
        name: row.name,
        created_at: system_time_from_ms(row.created_at_ms)?,
        db_path: root.join(row.db_path),
        last_synced: row.last_synced_ms.map(system_time_from_ms).transpose()?,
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
