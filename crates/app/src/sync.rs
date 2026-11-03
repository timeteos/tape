//! Syncing with other devices (ADR 0004).
//!
//! - [`AppNetwork`]: one per app. This device's identity, the real network
//!   (absent when disabled, or when the port is taken), discovery on the
//!   local network (finds members whose address changed), and [`AppPeers`].
//! - [`AppPeers`]: what the network trusts. The members of the open library
//!   (its `devices` table), plus the device a library is being joined from
//!   until its first sync brings the member list; addresses are remembered
//!   in the config store.
//! - [`start_library_sync`]: one per open library. Serves the replication
//!   protocol and syncs with every member: at once, then every
//!   [`SYNC_INTERVAL`], shortly after each local change, and when discovery
//!   finds a member. When operations arrive, the views are refreshed.

use std::collections::HashMap;
use std::net::SocketAddr;
use std::sync::{Arc, Mutex, MutexGuard, RwLock};
use std::time::Duration;

use tape_catalog::{CatalogOperationEvent, Device};
use tape_core::ops::{DeviceKey, DiscoverySecret};
use tape_network::PeerId;
use tape_network::discovery::{Discovery, DiscoveryConfig};
use tape_network::identity::{Identity, peer_id_of};
use tape_network::lan::{LanConfig, LanNetwork, Peers};
use tape_replication::{LibraryId, Replicator};
use tokio::runtime::Handle;
use tokio::sync::broadcast;
use tokio::task::JoinHandle;

use crate::managers::ConfigStore;
use crate::modes::app::AppState;
use crate::{AppCommand, CatalogLog, CommandSender, DeviceViewModel, Library};

pub(crate) const SYNC_INTERVAL: Duration = Duration::from_secs(30);
/// Wait this long after a local change before syncing, so that a burst of
/// edits (an import) is sent together.
const CHANGE_DELAY: Duration = Duration::from_millis(500);
/// Addresses kept per peer.
pub(crate) const MAX_ADDRESSES: usize = 4;
/// Longest a sync with one peer may take, so that a peer that stalls does
/// not hold up the others.
const SYNC_TIMEOUT: Duration = Duration::from_secs(120);

/// A new discovery secret for the open library (docs/operations.md,
/// SetDiscoverySecret): when it is created, and when a device is removed.
pub(crate) fn new_discovery_secret() -> DiscoverySecret {
    DiscoverySecret(rand::random())
}

pub(crate) struct AppNetwork {
    pub(crate) identity: Identity,
    /// This device's name, shown to the others.
    pub(crate) device_name: String,
    pub(crate) peers: Arc<AppPeers>,
    pub(crate) lan: Option<Arc<LanNetwork>>,
    pub(crate) discovery: Option<Discovery>,
}

impl AppNetwork {
    /// Start listening on `port`; `None` disables the network. Discovery
    /// runs alongside it when configured.
    pub(crate) async fn start(
        identity: Identity,
        device_name: String,
        store: ConfigStore,
        port: Option<u16>,
        discovery: Option<DiscoveryConfig>,
        runtime: Handle,
    ) -> Self {
        let mut addresses = store.peer_addresses().await.unwrap_or_else(|error| {
            eprintln!("[tape-app] cannot read known addresses: {}", error.message);
            HashMap::new()
        });
        for known in addresses.values_mut() {
            known.truncate(MAX_ADDRESSES);
        }
        let peers = Arc::new(AppPeers {
            own: identity.key(),
            members: RwLock::new(HashMap::new()),
            joining: RwLock::new(HashMap::new()),
            addresses: Mutex::new(addresses),
            store,
            runtime,
        });
        let lan = match port {
            None => None,
            Some(port) => {
                let config = LanConfig {
                    port,
                    ..LanConfig::default()
                };
                match LanNetwork::start(identity.clone(), peers.clone(), config).await {
                    Ok(lan) => {
                        eprintln!(
                            "[tape-app] listening for other devices on port {}",
                            lan.local_addr().port()
                        );
                        Some(Arc::new(lan))
                    }
                    Err(error) => {
                        eprintln!("[tape-app] syncing is unavailable: {error}");
                        None
                    }
                }
            }
        };
        let discovery = match (&lan, discovery) {
            (Some(lan), Some(config)) => {
                let port = lan.local_addr().port();
                let peers: Arc<dyn Peers> = peers.clone();
                match Discovery::start(identity.peer_id(), port, peers, config) {
                    Ok(discovery) => Some(discovery),
                    Err(error) => {
                        eprintln!("[tape-app] {error}; members are only found at known addresses");
                        None
                    }
                }
            }
            _ => None,
        };
        Self {
            identity,
            device_name,
            peers,
            lan,
            discovery,
        }
    }
}

pub(crate) struct AppPeers {
    own: DeviceKey,
    members: RwLock<HashMap<PeerId, DeviceKey>>,
    joining: RwLock<HashMap<PeerId, DeviceKey>>,
    addresses: Mutex<HashMap<PeerId, Vec<SocketAddr>>>,
    store: ConfigStore,
    runtime: Handle,
}

impl AppPeers {
    /// The members of the open library.
    pub(crate) fn set_members(&self, devices: &[Device]) {
        let members = devices
            .iter()
            .filter(|device| device.key != self.own)
            .map(|device| (peer_id_of(&device.key), device.key))
            .collect();
        *write(&self.members) = members;
        let mut joining = write(&self.joining);
        let members = read(&self.members);
        joining.retain(|peer, _| !members.contains_key(peer));
    }

    /// Trust the device a library is being joined from, until the library's
    /// member list arrives.
    pub(crate) fn trust_inviter(&self, key: DeviceKey, address: SocketAddr) {
        let peer = peer_id_of(&key);
        write(&self.joining).insert(peer.clone(), key);
        self.remember_address(&peer, address);
    }

    /// Every peer to sync with.
    pub(crate) fn sync_targets(&self) -> Vec<PeerId> {
        let mut peers: Vec<PeerId> = read(&self.members).keys().cloned().collect();
        peers.extend(read(&self.joining).keys().cloned());
        peers.sort();
        peers.dedup();
        peers
    }
}

impl Peers for AppPeers {
    fn trusted_key(&self, peer: &PeerId) -> Option<DeviceKey> {
        let member = read(&self.members).get(peer).copied();
        member
            .or_else(|| read(&self.joining).get(peer).copied())
            .filter(|key| *key != self.own)
    }

    fn addresses(&self, peer: &PeerId) -> Vec<SocketAddr> {
        lock(&self.addresses).get(peer).cloned().unwrap_or_default()
    }

    fn remember_address(&self, peer: &PeerId, address: SocketAddr) {
        {
            let mut addresses = lock(&self.addresses);
            let known = addresses.entry(peer.clone()).or_default();
            if known.first() == Some(&address) {
                return;
            }
            known.retain(|existing| *existing != address);
            known.insert(0, address);
            known.truncate(MAX_ADDRESSES);
        }
        let store = self.store.clone();
        let peer = peer.clone();
        self.runtime.spawn(async move {
            if let Err(error) = store.remember_address(&peer, address).await {
                eprintln!("[tape-app] cannot remember an address: {}", error.message);
            }
        });
    }
}

/// Aborts a task when dropped, so that the replication server stops with
/// the session that started it.
struct AbortOnDrop(JoinHandle<()>);

impl Drop for AbortOnDrop {
    fn drop(&mut self) {
        self.0.abort();
    }
}

/// Serve and sync the open library, for as long as its session lives.
pub(crate) fn start_library_sync(
    state: &AppState,
    network: &Arc<AppNetwork>,
    runtime: &Handle,
    commands: CommandSender<AppCommand>,
) {
    let Some(lan) = network.lan.clone() else {
        return;
    };
    let library = state.library.clone();
    let replicator = Arc::new(Replicator::new(
        LibraryId(library.info.library_id.clone()),
        Arc::new(library.replication_log()),
        lan,
    ));
    let server = AbortOnDrop(replicator.start_server());
    let state_for_task = state.clone();
    let network = Arc::clone(network);
    state.spawn_session_task(runtime, async move {
        let _server = server;
        run_sync_loop(state_for_task, library, network, replicator, commands).await;
    });
}

async fn run_sync_loop(
    state: AppState,
    library: Library,
    network: Arc<AppNetwork>,
    replicator: Arc<Replicator<CatalogLog, LanNetwork>>,
    commands: CommandSender<AppCommand>,
) {
    let own = network.identity.device_id();
    let mut events = library.catalog.subscribe_operations();
    let mut found = network.discovery.as_ref().map(Discovery::found);
    loop {
        sync_round(&state, &library, &network, &replicator).await;
        let next_round = tokio::time::Instant::now() + SYNC_INTERVAL;
        // Until the next round: refresh the views when operations arrive
        // (pulled by the round, or pushed by a peer); a local change, or a
        // member found at a new address, ends the wait early.
        loop {
            let change = tokio::select! {
                _ = tokio::time::sleep_until(next_round) => break,
                () = next_found(&mut found) => break,
                change = next_change(&mut events, own) => change,
            };
            let Some(mut change) = change else {
                return;
            };
            tokio::time::sleep(CHANGE_DELAY).await;
            while let Ok(event) = events.try_recv() {
                change.add(&event, own);
            }
            if change.remote {
                refresh_members(&state, &library, &network).await;
                let _ = commands.dispatch(AppCommand::RefreshLibrary);
            }
            if change.local {
                break;
            }
        }
    }
}

async fn sync_round(
    state: &AppState,
    library: &Library,
    network: &AppNetwork,
    replicator: &Replicator<CatalogLog, LanNetwork>,
) {
    refresh_members(state, library, network).await;
    let mut synced = Vec::new();
    for peer in network.peers.sync_targets() {
        let result = tokio::time::timeout(SYNC_TIMEOUT, replicator.sync_with(&peer)).await;
        match result {
            Err(_) => eprintln!("[tape-app] sync with {peer} timed out"),
            Ok(Ok(report)) => {
                if report.pulled > 0 || report.pushed > 0 {
                    eprintln!(
                        "[tape-app] synced with {peer}: {} received, {} sent",
                        report.pulled, report.pushed
                    );
                }
                synced.push(peer);
            }
            Ok(Err(error)) => eprintln!("[tape-app] sync with {peer} failed: {error}"),
        }
    }
    state.publish_reachable(synced);
}

/// Operations appended to the catalog since the last look.
#[derive(Debug, Default)]
struct Change {
    /// Written by this device: to send.
    local: bool,
    /// Received from others: to show.
    remote: bool,
}

impl Change {
    fn add(&mut self, event: &CatalogOperationEvent, own: tape_core::ops::DeviceId) {
        if event.operation.author() == own {
            self.local = true;
        } else {
            self.remote = true;
        }
    }
}

/// Wait until discovery finds a member; forever without discovery.
async fn next_found(found: &mut Option<broadcast::Receiver<PeerId>>) {
    let Some(receiver) = found else {
        return std::future::pending().await;
    };
    match receiver.recv().await {
        Ok(_) | Err(broadcast::error::RecvError::Lagged(_)) => {}
        Err(broadcast::error::RecvError::Closed) => {
            *found = None;
            std::future::pending().await
        }
    }
}

/// Wait for the next operation appended to the catalog. `None` when the
/// catalog is gone.
async fn next_change(
    events: &mut broadcast::Receiver<CatalogOperationEvent>,
    own: tape_core::ops::DeviceId,
) -> Option<Change> {
    let mut change = Change::default();
    match events.recv().await {
        Ok(event) => change.add(&event, own),
        Err(broadcast::error::RecvError::Lagged(_)) => {
            change.local = true;
            change.remote = true;
        }
        Err(broadcast::error::RecvError::Closed) => return None,
    }
    Some(change)
}

/// Reload the member list into the network's trust, into discovery (with
/// the library's secret) and into the view.
pub(crate) async fn refresh_members(state: &AppState, library: &Library, network: &AppNetwork) {
    match library.catalog.devices().await {
        Ok(devices) => {
            network.peers.set_members(&devices);
            if let Some(discovery) = &network.discovery {
                match library.catalog.discovery_secret().await {
                    Ok(secret) => {
                        let members = devices.iter().map(|device| peer_id_of(&device.key));
                        discovery.set_library(secret, members.collect());
                    }
                    Err(error) => {
                        eprintln!("[tape-app] cannot read the discovery secret: {error:?}");
                    }
                }
            }
            let own = network.identity.key();
            let views = devices
                .into_iter()
                .map(|device| DeviceViewModel {
                    id: device.id.to_string(),
                    name: device.name,
                    this_device: device.key == own,
                    reachable: false,
                })
                .collect();
            state.publish_devices(views);
        }
        Err(error) => eprintln!("[tape-app] cannot read the library's devices: {error:?}"),
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

fn read<T>(lock: &RwLock<T>) -> std::sync::RwLockReadGuard<'_, T> {
    lock.read().unwrap_or_else(|poisoned| poisoned.into_inner())
}

fn write<T>(lock: &RwLock<T>) -> std::sync::RwLockWriteGuard<'_, T> {
    lock.write()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}
