//! What exists once per device, whichever library is open, and for as long
//! as the app runs: who this device is, its database, and its network.
//!
//! The device is loaded when the app opens (`crate::tape`), before any
//! state that can use it: the onboarding and app states hold it, the loading and
//! error states do not.

use std::collections::HashMap;
use std::sync::{Arc, Mutex as StdMutex};

use tape_network::discovery::{Discovery, DiscoveryConfig};
use tape_network::identity::Identity;
use tape_network::lan::{LanConfig, LanNetwork, Peers};
use tokio::runtime::Handle;
use tokio::sync::{Mutex, broadcast};
use tokio::task::JoinHandle;

use crate::devices::device_name::DeviceName;
use crate::devices::sync::{AppPeers, MAX_ADDRESSES};
use crate::files::downloads::{PendingDownloads, RowChanges};
use crate::runtime::RuntimeNode;
use crate::store::ConfigStore;
use crate::{
    AppError, AppResult, DeviceSettings, LibraryStorageService, TapeAppConfig, TapeAppServices,
};

pub(crate) struct Device {
    /// This device's key pair: who it is to the other devices.
    pub(crate) identity: Identity,
    /// Its name, shown to the other devices.
    pub(crate) name: DeviceName,
    pub(crate) name_refresh: Mutex<()>,
    /// The device database: the libraries, the settings, the addresses of
    /// other devices, and the device storage (`store.files`).
    pub(crate) store: ConfigStore,
    pub(crate) settings: RuntimeNode<DeviceSettings>,
    /// Serializes disk writes of `DeviceSettings` (ADR 0013).
    settings_write: Arc<Mutex<()>>,
    /// Latest optimistic background write, awaited on shutdown.
    settings_task: StdMutex<Option<JoinHandle<()>>>,
    /// Each change of a `downloading` row of the device storage (ADR 0005):
    /// the open library's table and its file reports (ADR 0001, section 4,
    /// `AcquiredFiles`) follow them.
    pub(crate) row_changes: RowChanges,
    /// Blobs queued for download and waiting for a ticket, in memory.
    pub(crate) pending_downloads: PendingDownloads,
    /// `None`: syncing is off (not asked for, or the network cannot start).
    pub(crate) network: Option<Network>,
    /// Held while deleting the files no track has any more, from finding
    /// them unused to deleting them, and by an import from placing a file
    /// to writing its track: a file an import just reused is never deleted
    /// as unused.
    pub(crate) unused_files: Arc<tokio::sync::Mutex<()>>,
}

/// The device on the network (ADR 0004), present or absent as a whole.
pub(crate) struct Network {
    pub(crate) lan: Arc<LanNetwork>,
    /// Whom the network trusts, and where they listen.
    pub(crate) peers: Arc<AppPeers>,
    /// Finds members whose address changed; `None` when not configured, or
    /// when it cannot start.
    pub(crate) discovery: Option<Discovery>,
    /// The device's downloads (ADR 0005): one downloader whichever library
    /// asked, since the files and their rows are the device's.
    pub(crate) downloads: tape_transfer::Downloads,
    /// Held by `set_foreground`, whole.
    transition: Mutex<()>,
}

impl Device {
    /// Open the device database, read this device's key and name, and start
    /// the network if `config` asks for it.
    pub(crate) async fn open(
        config: &TapeAppConfig,
        services: &TapeAppServices,
    ) -> AppResult<Self> {
        log::info!("opening config store {}", config.db_path.display());
        let store = ConfigStore::open_with_files(config.db_path.clone(), config.files_path.clone())
            .await
            .map_err(|error| AppError::Failed(format!("failed to open config store: {error}")))?;
        let settings = RuntimeNode::named("device.settings", store.device_settings().await);
        let name = store
            .device_name(&config.device_name)
            .await
            .map_err(|error| {
                AppError::Failed(format!("failed to read the device name: {error}"))
            })?;
        let identity = store
            .device_identity(&config.machine_id)
            .await
            .map_err(|error| AppError::Failed(format!("failed to read the device key: {error}")))?;
        let (row_changes, _) = broadcast::channel(1024);
        let pending_downloads = PendingDownloads::default();
        let network = if config.sync {
            Network::start(
                &identity,
                &store,
                config.discovery.clone(),
                &row_changes,
                &pending_downloads,
                services.library_storage.clone(),
            )
            .await
        } else {
            None
        };
        if network.is_none() {
            // Nothing else settles the files a stopped run was writing.
            crate::files::imports::settle_leftovers(&store.files).await;
        }
        Ok(Self {
            identity,
            name: DeviceName::new(name, services.device_name.clone()),
            name_refresh: Mutex::default(),
            store,
            settings,
            settings_write: Arc::new(Mutex::new(())),
            settings_task: StdMutex::new(None),
            row_changes,
            pending_downloads,
            network,
            unused_files: Arc::default(),
        })
    }

    /// Optimistically update navigation preferences in memory and persist them
    /// in the background so view and sort clicks never block on disk fsync.
    pub(crate) fn edit_settings(&self, edit: impl FnOnce(&mut DeviceSettings)) {
        self.settings.update(edit);
        let store = self.store.clone();
        let settings = self.settings.clone();
        let lock = self.settings_write.clone();
        let handle = tokio::spawn(async move {
            let _guard = lock.lock().await;
            let latest = settings.current();
            if let Err(error) = store.set_device_settings(&latest).await {
                log::warn!("could not save device settings: {error}");
            }
        });
        *self.settings_task.lock().unwrap_or_else(|e| e.into_inner()) = Some(handle);
    }

    /// Apply a settings edit and wait until it has reached disk. A failed write
    /// leaves `self.settings` unchanged so it never leaks into a later save.
    pub(crate) async fn update_settings(
        &self,
        edit: impl Fn(&mut DeviceSettings),
    ) -> AppResult<(DeviceSettings, DeviceSettings)> {
        let _guard = self.settings_write.lock().await;
        let previous = self.settings.current();
        let mut next = previous.clone();
        edit(&mut next);
        self.store.set_device_settings(&next).await?;
        self.settings.update(&edit);
        Ok((previous, next))
    }

    /// Wait for the latest optimistic settings write to finish before exit.
    pub(crate) async fn flush_settings(&self) {
        let handle = self
            .settings_task
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .take();
        if let Some(handle) = handle {
            let _ = handle.await;
        }
    }
}

impl Network {
    /// Serve only while the app is in the foreground (ADR 0004, section 5):
    /// going back there listens on a new port and announces it.
    pub(crate) async fn set_foreground(&self, foreground: bool) {
        // One transition at a time: the last call wins whole.
        let _transition = self.transition.lock().await;
        // Always closed and withdrawn first: coming back replaces even a
        // listener that missed its pause (left while loading), which the
        // system may have reclaimed, and a failed resume leaves no old
        // port announced.
        self.lan.pause().await;
        if let Some(discovery) = &self.discovery {
            discovery.set_port(None);
        }
        if !foreground {
            return;
        }
        if let Err(error) = self.lan.resume().await {
            log::warn!("syncing is unavailable: {error}");
            return;
        }
        let port = self.lan.local_addr().port();
        log::info!("listening for other devices on port {port}");
        if let Some(discovery) = &self.discovery {
            discovery.set_port(Some(port));
        }
        self.peers.manual_sync_wanted.notify_one();
    }

    /// Listen, with discovery alongside when configured. `None` when the
    /// network cannot start.
    async fn start(
        identity: &Identity,
        store: &ConfigStore,
        discovery: Option<DiscoveryConfig>,
        row_changes: &RowChanges,
        pending_downloads: &PendingDownloads,
        paths: Arc<dyn LibraryStorageService>,
    ) -> Option<Self> {
        let mut addresses = store.peer_addresses().await.unwrap_or_else(|error| {
            log::warn!("cannot read known addresses: {error}");
            HashMap::new()
        });
        for known in addresses.values_mut() {
            known.truncate(MAX_ADDRESSES);
        }
        let peers = Arc::new(AppPeers::new(
            identity.key(),
            addresses,
            store.clone(),
            &Handle::current(),
        ));
        let lan =
            match LanNetwork::start(identity.clone(), peers.clone(), LanConfig::default()).await {
                Ok(lan) => Arc::new(lan),
                Err(error) => {
                    log::warn!("syncing is unavailable: {error}");
                    return None;
                }
            };
        let port = lan.local_addr().port();
        log::info!("listening for other devices on port {port}");
        // Announced at this port; `set_foreground` announces the next ones.
        let mut discovery = discovery.and_then(|config| {
            let trusted: Arc<dyn Peers> = peers.clone();
            Discovery::start(identity.peer_id(), port, trusted, config)
                .inspect_err(|error| {
                    log::warn!("{error}; members are only found at known addresses");
                })
                .ok()
        });
        if let Some(discovery) = &mut discovery {
            discovery.enable_probing(lan.clone());
        }
        let downloads = crate::files::downloads::start_device_downloads(
            &lan,
            store.files.clone(),
            paths,
            row_changes.clone(),
            pending_downloads.clone(),
        );
        Some(Self {
            lan,
            peers,
            discovery,
            downloads,
            transition: Mutex::default(),
        })
    }
}
