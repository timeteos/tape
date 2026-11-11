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
//!   finds a member. When operations arrive, the views are refreshed; the
//!   replicator's activity is shown per device ([`device_sync`]).

use std::collections::HashMap;
use std::net::SocketAddr;
use std::sync::{Arc, Mutex, MutexGuard, RwLock};
use std::time::Duration;

use tape_catalog::{CatalogOperationEvent, Device};
use tape_core::ops::{DeviceId, DeviceKey, DiscoverySecret};
use tape_network::NetworkError;
use tape_network::PeerId;
use tape_network::discovery::{Discovery, DiscoveryConfig};
use tape_network::identity::{Identity, peer_id_of};
use tape_network::lan::{LanConfig, LanNetwork, Peers};
use tape_replication::{Activity, LibraryId, RemoteError, ReplicationError, Replicator};
use tokio::runtime::Handle;
use tokio::sync::{Notify, broadcast, mpsc};
use tokio::task::JoinHandle;

use crate::managers::ConfigStore;
use crate::modes::app::AppState;
use crate::{
    AppCommand, CatalogLog, CommandSender, DeviceSyncViewModel, DeviceViewModel, Library,
    SyncProblem, SyncProgressViewModel,
};

pub(crate) const SYNC_INTERVAL: Duration = Duration::from_secs(30);
/// Wait this long after a local change before syncing, so that a burst of
/// edits (an import) is sent together.
const CHANGE_DELAY: Duration = Duration::from_millis(500);
/// Addresses kept per peer.
pub(crate) const MAX_ADDRESSES: usize = 4;
/// Longest a sync with one peer may take, so that a peer that stalls does
/// not hold up the others.
const SYNC_TIMEOUT: Duration = Duration::from_secs(120);

/// A new discovery secret for the open library (ADR 0001,
/// SetDiscoverySecret): when it is created, and when a device is removed.
pub(crate) fn new_discovery_secret() -> DiscoverySecret {
    DiscoverySecret(rand::random())
}

/// A new device id, for a membership that starts: this device creating a
/// library, or a device being paired into it (ADR 0001, "Device
/// id"). Never reused.
pub(crate) fn new_device_id() -> DeviceId {
    DeviceId(rand::random())
}

pub(crate) struct AppNetwork {
    pub(crate) identity: Identity,
    pub(crate) config_store: ConfigStore,
    /// This device's name, shown to the others.
    pub(crate) device_name: crate::device_name::DeviceName,
    pub(crate) peers: Arc<AppPeers>,
    pub(crate) lan: Option<Arc<LanNetwork>>,
    pub(crate) discovery: Option<Discovery>,
    /// The device's downloads (ADR 0005): one downloader for the device,
    /// whichever library is open, since the files and their rows are the
    /// device's. Nothing without a network.
    pub(crate) downloads: Option<tape_transfer::Downloads>,
    /// The open library's catalog, whose `downloading` table the downloads
    /// keep.
    pub(crate) open_catalog: crate::downloads::OpenCatalog,
    /// Each file a download finished (ADR 0001, section 4, `AcquiredFile`).
    /// Exists without a network too.
    pub(crate) finished: broadcast::Sender<tape_core::ops::BlobId>,
}

impl AppNetwork {
    /// Start listening on `port`; `None` disables the network. Discovery
    /// runs alongside it when configured.
    pub(crate) async fn start(
        identity: Identity,
        device_name: crate::device_name::DeviceName,
        store: ConfigStore,
        port: Option<u16>,
        discovery: Option<DiscoveryConfig>,
        runtime: Handle,
        paths: Arc<dyn crate::LibraryStorageService>,
    ) -> Self {
        let files = store.files.clone();
        let mut addresses = store.peer_addresses().await.unwrap_or_else(|error| {
            eprintln!("[tape-app] cannot read known addresses: {}", error.message);
            HashMap::new()
        });
        for known in addresses.values_mut() {
            known.truncate(MAX_ADDRESSES);
        }
        let peers = Arc::new(AppPeers::new(
            identity.key(),
            addresses,
            store.clone(),
            &runtime,
        ));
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
        let (finished, _) = broadcast::channel(1024);
        let open_catalog = crate::downloads::OpenCatalog::default();
        let downloads = lan.as_ref().map(|lan| {
            crate::downloads::start_device_downloads(
                lan,
                &peers,
                files,
                paths,
                finished.clone(),
                open_catalog.clone(),
            )
        });
        Self {
            identity,
            config_store: store,
            device_name,
            peers,
            lan,
            discovery,
            downloads,
            open_catalog,
            finished,
        }
    }
}

pub(crate) struct AppPeers {
    own: DeviceKey,
    trust: RwLock<Trust>,
    addresses: Mutex<HashMap<PeerId, Vec<SocketAddr>>>,
    /// Address lists to store, in the order they changed (one writer, so
    /// that an older list never overwrites a newer one).
    persist: mpsc::UnboundedSender<(PeerId, Vec<SocketAddr>)>,
    /// A download failed with a member: check now, without waiting for the
    /// next round. Only downloads notify it (a failed sync does not, or a
    /// gone member would make rounds loop).
    pub(crate) sync_wanted: Notify,
}

/// Who the network trusts.
#[derive(Default)]
struct Trust {
    /// The members of the open library.
    members: HashMap<PeerId, DeviceKey>,
    /// The device a library is being joined from, until the library's
    /// member list arrives.
    inviter: Option<(PeerId, DeviceKey)>,
    /// The open library's id: files are asked of its members, for it.
    library: Option<String>,
}

impl AppPeers {
    fn new(
        own: DeviceKey,
        addresses: HashMap<PeerId, Vec<SocketAddr>>,
        store: ConfigStore,
        runtime: &Handle,
    ) -> Self {
        let (persist, mut changes) = mpsc::unbounded_channel::<(PeerId, Vec<SocketAddr>)>();
        runtime.spawn(async move {
            while let Some((peer, addresses)) = changes.recv().await {
                if let Err(error) = store.set_peer_addresses(&peer, &addresses).await {
                    eprintln!("[tape-app] cannot remember an address: {}", error.message);
                }
            }
        });
        Self {
            own,
            trust: RwLock::new(Trust::default()),
            addresses: Mutex::new(addresses),
            persist,
            sync_wanted: Notify::new(),
        }
    }

    /// The members of the open library. The inviter is dropped once it is
    /// one of them.
    pub(crate) fn set_members(&self, devices: &[Device]) {
        let members: HashMap<PeerId, DeviceKey> = devices
            .iter()
            .filter(|device| device.key != self.own)
            .map(|device| (peer_id_of(&device.key), device.key))
            .collect();
        let mut trust = write(&self.trust);
        if let Some((peer, _)) = &trust.inviter
            && members.contains_key(peer)
        {
            trust.inviter = None;
        }
        trust.members = members;
    }

    /// Trust the device a library is being joined from, until the library's
    /// member list arrives.
    pub(crate) fn trust_inviter(&self, key: DeviceKey, address: SocketAddr) {
        let peer = peer_id_of(&key);
        write(&self.trust).inviter = Some((peer.clone(), key));
        self.remember_address(&peer, address);
    }

    /// The library whose members these are.
    pub(crate) fn set_library(&self, library: &str) {
        write(&self.trust).library = Some(library.to_owned());
    }

    pub(crate) fn library(&self) -> Option<String> {
        read(&self.trust).library.clone()
    }

    /// Whether `peer` is a member of the open library (the device it is
    /// being joined from is not, yet).
    pub(crate) fn is_member(&self, peer: &PeerId) -> bool {
        read(&self.trust).members.contains_key(peer)
    }

    /// Every peer to sync with.
    pub(crate) fn sync_targets(&self) -> Vec<PeerId> {
        let trust = read(&self.trust);
        let mut peers: Vec<PeerId> = trust.members.keys().cloned().collect();
        peers.extend(trust.inviter.iter().map(|(peer, _)| peer.clone()));
        peers.sort();
        peers.dedup();
        peers
    }
}

impl Peers for AppPeers {
    fn trusted_key(&self, peer: &PeerId) -> Option<DeviceKey> {
        let trust = read(&self.trust);
        let inviter = trust
            .inviter
            .as_ref()
            .filter(|(inviter, _)| inviter == peer)
            .map(|(_, key)| key);
        trust
            .members
            .get(peer)
            .or(inviter)
            .copied()
            .filter(|key| *key != self.own)
    }

    fn addresses(&self, peer: &PeerId) -> Vec<SocketAddr> {
        lock(&self.addresses).get(peer).cloned().unwrap_or_default()
    }

    fn remember_address(&self, peer: &PeerId, address: SocketAddr) {
        let mut addresses = lock(&self.addresses);
        let known = addresses.entry(peer.clone()).or_default();
        if known.first() == Some(&address) {
            return;
        }
        known.retain(|existing| *existing != address);
        known.insert(0, address);
        known.truncate(MAX_ADDRESSES);
        // Sent under the lock, so that lists are stored in the order they
        // changed.
        let _ = self.persist.send((peer.clone(), known.clone()));
    }
}

/// Aborts a task when dropped, so that the replication server stops with
/// the session that started it.
pub(crate) struct AbortOnDrop(pub(crate) JoinHandle<()>);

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
    let mut activity = replicator.activity();
    let shown = state.clone();
    state.spawn_session_task(runtime, async move {
        let mut last_synced = HashMap::new();
        while activity.changed().await.is_ok() {
            let current = activity.borrow_and_update().clone();
            shown.publish_sync(device_sync(&current, &mut last_synced));
        }
    });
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
    let own = library.device_id();
    let mut events = library.catalog.subscribe_operations();
    let mut found = network.discovery.as_ref().map(Discovery::found);
    let library_id = library.info.library_id.clone();
    // A joined library asks for its covers once, after its first sync.
    let mut covers_wanted = match network.config_store.covers_wanted(&library_id).await {
        Ok(wanted) => wanted,
        Err(error) => {
            eprintln!(
                "[tape-app] cannot read the covers request: {}",
                error.message
            );
            false
        }
    };
    loop {
        let synced = sync_round(&state, &library, &network, &replicator).await;
        if synced && covers_wanted {
            // Kept for a later round if the catalog could not be read.
            match crate::downloads::download_covers(&state).await {
                Ok(()) => {
                    covers_wanted = false;
                    if let Err(error) = network
                        .config_store
                        .set_covers_wanted(&library_id, false)
                        .await
                    {
                        eprintln!(
                            "[tape-app] cannot clear the covers request: {}",
                            error.message
                        );
                    }
                }
                Err(error) => eprintln!("[tape-app] cannot request the covers: {}", error.message),
            }
        }
        let next_round = tokio::time::Instant::now() + SYNC_INTERVAL;
        // Until the next round: refresh the views when operations arrive
        // (pulled by the round, or pushed by a peer); a local change, a
        // member found at a new address, or a download failing with a
        // member, ends the wait early.
        loop {
            let change = tokio::select! {
                _ = tokio::time::sleep_until(next_round) => break,
                () = next_found(&mut found) => break,
                () = network.peers.sync_wanted.notified() => break,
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
) -> bool {
    refresh_members(state, library, network).await;
    let mut synced = false;
    for peer in network.peers.sync_targets() {
        let result = tokio::time::timeout(SYNC_TIMEOUT, replicator.sync_with(&peer)).await;
        match result {
            Err(_) => eprintln!("[tape-app] sync with {peer} timed out"),
            Ok(Ok(report)) => {
                synced = true;
                if report.pulled > 0 || report.pushed > 0 {
                    eprintln!(
                        "[tape-app] synced with {peer}: {} received, {} sent",
                        report.pulled, report.pushed
                    );
                }
            }
            Ok(Err(error)) => eprintln!("[tape-app] sync with {peer} failed: {error}"),
        }
    }
    synced
}

/// The last round of a device that is leaving: once it has removed itself,
/// peers cannot pull from it, so it pushes to every member at the same time
/// and waits until they are done or `deadline` has passed. Members that
/// cannot be reached cost nothing beyond the deadline.
///
/// It uses a replicator of its own (the session's belongs to the sync loop,
/// which keeps running meanwhile: syncs may overlap, ADR 0001).
pub(crate) async fn final_round(
    state: &AppState,
    network: &AppNetwork,
    deadline: Duration,
) -> usize {
    let Some(lan) = network.lan.clone() else {
        return 0;
    };
    // The members after the removal: this device is no longer one of them.
    refresh_members(state, &state.library, network).await;
    let targets = network.peers.sync_targets();
    if targets.is_empty() {
        return 0;
    }
    let replicator = Arc::new(Replicator::new(
        LibraryId(state.library.info.library_id.clone()),
        Arc::new(state.library.replication_log()),
        lan,
    ));
    let mut syncs = tokio::task::JoinSet::new();
    for peer in targets {
        let replicator = Arc::clone(&replicator);
        syncs.spawn(async move {
            let result = replicator.sync_with(&peer).await;
            if let Err(error) = &result {
                eprintln!("[tape-app] last sync with {peer} failed: {error}");
            }
            result.is_ok()
        });
    }
    let mut reached = 0;
    // Dropping the set at the deadline aborts the syncs still running.
    let _ = tokio::time::timeout(deadline, async {
        while let Some(done) = syncs.join_next().await {
            if done.unwrap_or(false) {
                reached += 1;
            }
        }
    })
    .await;
    reached
}

/// The replicator's activity as each device's sync status, by peer id.
/// `last_synced` remembers the last success of each peer, since the
/// activity only keeps the last outcome.
fn device_sync(
    activity: &Activity,
    last_synced: &mut HashMap<PeerId, u64>,
) -> HashMap<String, DeviceSyncViewModel> {
    activity
        .iter()
        .map(|(peer, peer_activity)| {
            let mut problem = None;
            if let Some(outcome) = &peer_activity.last {
                match &outcome.result {
                    Ok(report) => {
                        last_synced.insert(peer.clone(), outcome.at.0);
                        if !report.held.is_empty() || !report.held_by_peer.is_empty() {
                            problem = Some(SyncProblem::ClockAhead);
                        }
                    }
                    Err(error) => problem = Some(sync_problem(error)),
                }
            }
            let progress = peer_activity.running.map(|progress| SyncProgressViewModel {
                received: progress.received,
                to_receive: progress.to_receive,
                sent: progress.sent,
                to_send: progress.to_send,
            });
            let status = DeviceSyncViewModel {
                progress,
                last_synced_at_ms: last_synced.get(peer).copied(),
                problem,
            };
            (peer.0.clone(), status)
        })
        .collect()
}

fn sync_problem(error: &ReplicationError) -> SyncProblem {
    match error {
        ReplicationError::Network(NetworkError::Unreachable(_) | NetworkError::Timeout(_)) => {
            SyncProblem::Unreachable
        }
        // It runs, but serves no library or another one.
        ReplicationError::Network(NetworkError::NoHandler { .. })
        | ReplicationError::Remote(RemoteError::WrongLibrary { .. }) => SyncProblem::LibraryNotOpen,
        ReplicationError::Interrupted => SyncProblem::Interrupted,
        error => SyncProblem::Failed(error.to_string()),
    }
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
                    peer: peer_id_of(&device.key).0,
                    name: device.name,
                    this_device: device.key == own,
                    sync: DeviceSyncViewModel::default(),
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

#[cfg(test)]
mod tests {
    use super::*;

    /// Rapid updates (discovery reports several addresses at once) are
    /// stored in the order they happened, and found again after a restart.
    #[test]
    fn remembered_addresses_survive_a_restart_in_order() {
        let runtime = tokio::runtime::Runtime::new().unwrap();
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.db");
        let open = || runtime.block_on(ConfigStore::open(path.clone())).unwrap();
        let own = Identity::generate().unwrap().key();
        let peer = PeerId::from("00000000000000aa");
        let address = |last: u8| SocketAddr::from(([192, 168, 1, last], 47474));

        let store = open();
        let peers = AppPeers::new(own, HashMap::new(), store.clone(), runtime.handle());
        for last in [1, 2, 3, 2, 4, 5, 6, 3] {
            peers.remember_address(&peer, address(last));
        }
        let expected = vec![address(3), address(6), address(5), address(4)];
        assert_eq!(peers.addresses(&peer), expected);

        // Stored by a background writer: wait for it.
        runtime.block_on(async {
            tokio::time::timeout(Duration::from_secs(5), async {
                while store.peer_addresses().await.unwrap().get(&peer) != Some(&expected) {
                    tokio::time::sleep(Duration::from_millis(10)).await;
                }
            })
            .await
            .expect("addresses stored in order")
        });
        drop((peers, store));

        let store = open();
        let stored = runtime.block_on(store.peer_addresses()).unwrap();
        let restarted = AppPeers::new(own, stored, store, runtime.handle());
        assert_eq!(restarted.addresses(&peer), expected);
    }

    #[test]
    fn a_device_listed_twice_is_trusted_until_its_last_row_goes() {
        // Two concurrent pairings of the tablet (ADR 0001,
        // AddDevice): two rows, one key.
        let runtime = tokio::runtime::Runtime::new().unwrap();
        let dir = tempfile::tempdir().unwrap();
        let store = runtime
            .block_on(ConfigStore::open(dir.path().join("device.db")))
            .unwrap();
        let own = Identity::generate().unwrap().key();
        let tablet = Identity::generate().unwrap().key();
        let peers = AppPeers::new(own, HashMap::new(), store, runtime.handle());
        let row = |id: u64| Device {
            id: DeviceId(id),
            key: tablet,
            name: "Tablet".to_owned(),
        };
        let peer = peer_id_of(&tablet);
        peers.set_members(&[row(1), row(2)]);
        assert_eq!(peers.trusted_key(&peer), Some(tablet));
        assert_eq!(peers.sync_targets(), vec![peer.clone()]);
        peers.set_members(&[row(2)]);
        assert!(peers.is_member(&peer));
        peers.set_members(&[]);
        assert_eq!(peers.trusted_key(&peer), None);
        assert!(!peers.is_member(&peer));
    }

    #[test]
    fn the_inviter_is_trusted_until_it_is_a_member() {
        let runtime = tokio::runtime::Runtime::new().unwrap();
        let dir = tempfile::tempdir().unwrap();
        let store = runtime
            .block_on(ConfigStore::open(dir.path().join("config.db")))
            .unwrap();
        let own = Identity::generate().unwrap().key();
        let inviter = Identity::generate().unwrap().key();
        let other = Identity::generate().unwrap().key();
        let peers = AppPeers::new(own, HashMap::new(), store, runtime.handle());
        let device = |key: DeviceKey| Device {
            id: DeviceId(u64::from_str_radix(&peer_id_of(&key).0, 16).unwrap()),
            key,
            name: "device".to_owned(),
        };

        peers.trust_inviter(inviter, SocketAddr::from(([192, 168, 1, 2], 47474)));
        assert_eq!(peers.trusted_key(&peer_id_of(&inviter)), Some(inviter));
        // A member list without it (not synced yet) keeps trusting it.
        peers.set_members(&[device(own), device(other)]);
        assert_eq!(peers.trusted_key(&peer_id_of(&inviter)), Some(inviter));
        assert_eq!(peers.sync_targets().len(), 2);
        // Once it is a member, it is trusted as such, and only as long.
        peers.set_members(&[device(own), device(inviter)]);
        peers.set_members(&[device(own)]);
        assert_eq!(peers.trusted_key(&peer_id_of(&inviter)), None);
        // This device never trusts itself.
        assert_eq!(peers.trusted_key(&peer_id_of(&own)), None);
        assert!(peers.sync_targets().is_empty());
    }

    #[test]
    fn activity_becomes_each_device_sync_status() {
        use tape_core::ops::{Clock, DeviceId, Timestamp};
        use tape_replication::{Outcome, PeerActivity, Progress, SyncReport};

        let phone = PeerId::from("00000000000000aa");
        let tablet = PeerId::from("00000000000000bb");
        let ok = |at: u64, report: SyncReport| Outcome {
            at: Timestamp(at),
            result: Ok(report),
        };
        let failed = |at: u64, error: ReplicationError| Outcome {
            at: Timestamp(at),
            result: Err(error),
        };
        let mut last_synced = HashMap::new();

        // The phone synced; the tablet is being synced.
        let progress = Progress {
            received: 3,
            to_receive: 10,
            sent: 0,
            to_send: 0,
        };
        let activity: Activity = [
            (
                phone.clone(),
                PeerActivity {
                    running: None,
                    last: Some(ok(1_000, SyncReport::default())),
                },
            ),
            (
                tablet.clone(),
                PeerActivity {
                    running: Some(progress),
                    last: None,
                },
            ),
        ]
        .into();
        let shown = device_sync(&activity, &mut last_synced);
        assert_eq!(
            shown[&phone.0],
            DeviceSyncViewModel {
                progress: None,
                last_synced_at_ms: Some(1_000),
                problem: None,
            }
        );
        assert_eq!(shown[&tablet.0].progress.unwrap().received, 3);
        assert_eq!(shown[&tablet.0].last_synced_at_ms, None);

        // The phone left the network: unreachable, but its last sync is
        // still known. The tablet's clock is a week ahead.
        let mut held = Clock::new();
        held.set(DeviceId(0xbb), 4);
        let activity: Activity = [
            (
                phone.clone(),
                PeerActivity {
                    running: None,
                    last: Some(failed(
                        2_000,
                        ReplicationError::Network(NetworkError::Unreachable(phone.clone())),
                    )),
                },
            ),
            (
                tablet.clone(),
                PeerActivity {
                    running: None,
                    last: Some(ok(
                        2_000,
                        SyncReport {
                            held,
                            ..SyncReport::default()
                        },
                    )),
                },
            ),
        ]
        .into();
        let shown = device_sync(&activity, &mut last_synced);
        assert_eq!(shown[&phone.0].problem, Some(SyncProblem::Unreachable));
        assert_eq!(shown[&phone.0].last_synced_at_ms, Some(1_000));
        assert_eq!(shown[&tablet.0].problem, Some(SyncProblem::ClockAhead));
        assert_eq!(shown[&tablet.0].last_synced_at_ms, Some(2_000));

        for (error, problem) in [
            (ReplicationError::Interrupted, SyncProblem::Interrupted),
            (
                ReplicationError::Remote(RemoteError::WrongLibrary {
                    served: LibraryId::from("other"),
                }),
                SyncProblem::LibraryNotOpen,
            ),
            (
                ReplicationError::Protocol("bad".into()),
                SyncProblem::Failed("protocol violation: bad".into()),
            ),
        ] {
            assert_eq!(sync_problem(&error), problem);
        }
    }
}
