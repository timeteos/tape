//! Syncing with other devices (ADR 0004), over the device's network
//! (`crate::device::Network`).
//!
//! - [`AppPeers`]: the open library's credential, known peers and removed keys.
//!   Pairing persists the inviter and credential before the first sync.
//!   Addresses are remembered in the config store.
//! - [`first_sync`]: the first sync of a library just joined, in onboarding,
//!   before any session exists.
//! - [`start_library_sync`]: one per open library. Serves the replication
//!   protocol and syncs with every member: at once, then every
//!   [`SYNC_INTERVAL`], shortly after each local change, and when discovery
//!   finds a member. When operations arrive, the views are refreshed; the
//!   replicator's activity is shown per device ([`device_sync`]). After
//!   each round with a successful sync, the covers this device lacks are
//!   asked for (ADR 0005, "Covers").

use std::collections::HashMap;
use std::net::SocketAddr;
use std::sync::{Arc, Mutex, MutexGuard, RwLock};
use std::time::Duration;

use tape_catalog::{CatalogCommit, Device};
use tape_core::ops::{DeviceId, DeviceKey, DiscoverySecret};
use tape_network::NetworkError;
use tape_network::PeerId;
use tape_network::discovery::Discovery;
use tape_network::identity::peer_id_of;
use tape_network::lan::{LanNetwork, Peers};
use tape_replication::{Activity, LibraryId, RemoteError, ReplicationError, Replicator};
use tokio::runtime::Handle;
use tokio::sync::{Notify, broadcast, mpsc};
use tokio::task::JoinHandle;

use crate::device::Network;
use crate::state::app::AppState;
use crate::store::ConfigStore;
use crate::{
    AppError, CatalogLog, DeviceSyncViewModel, DeviceViewModel, Library, SyncProblem,
    SyncProgressViewModel,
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
/// How long the first sync of a joined library waits before it tries again.
const RETRY_DELAY: Duration = Duration::from_secs(5);

/// The lifetime library credential, drawn only at creation (ADR 0001).
pub(crate) fn new_discovery_secret() -> DiscoverySecret {
    DiscoverySecret(rand::random())
}

/// A new device id, for a membership that starts: this device creating a
/// library, or a device being paired into it (ADR 0001, "Device
/// id"). Never reused.
pub(crate) fn new_device_id() -> DeviceId {
    DeviceId(rand::random())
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
    /// The user asked for a manual sync: run a full round now (including
    /// covers and automatic downloads).
    pub(crate) manual_sync_wanted: Notify,
}

/// Who the network trusts.
#[derive(Default)]
struct Trust {
    /// The members of the open library.
    members: HashMap<PeerId, DeviceKey>,
    secret: Option<DiscoverySecret>,
    removed: Vec<DeviceKey>,
    discovered: HashMap<PeerId, DeviceKey>,
}

impl AppPeers {
    pub(crate) fn new(
        own: DeviceKey,
        addresses: HashMap<PeerId, Vec<SocketAddr>>,
        store: ConfigStore,
        runtime: &Handle,
    ) -> Self {
        let (persist, mut changes) = mpsc::unbounded_channel::<(PeerId, Vec<SocketAddr>)>();
        runtime.spawn(async move {
            while let Some((peer, addresses)) = changes.recv().await {
                if let Err(error) = store.set_peer_addresses(&peer, &addresses).await {
                    log::warn!("cannot remember an address: {error}");
                }
            }
        });
        Self {
            own,
            trust: RwLock::new(Trust::default()),
            addresses: Mutex::new(addresses),
            persist,
            sync_wanted: Notify::new(),
            manual_sync_wanted: Notify::new(),
        }
    }

    pub(crate) fn clear(&self) {
        *write(&self.trust) = Trust::default();
    }

    /// Known peers to dial and recognize through discovery.
    pub(crate) fn set_members(&self, devices: &[Device]) {
        let members: HashMap<PeerId, DeviceKey> = devices
            .iter()
            .filter(|device| device.key != self.own)
            .map(|device| (peer_id_of(&device.key), device.key))
            .collect();
        let mut trust = write(&self.trust);
        trust
            .discovered
            .retain(|peer, _| !members.contains_key(peer));
        trust.members = members;
    }

    /// Whether the open library has an active membership for this peer.
    pub(crate) fn is_member(&self, peer: &PeerId) -> bool {
        read(&self.trust).members.contains_key(peer)
    }

    /// Every peer to sync with.
    pub(crate) fn sync_targets(&self) -> Vec<PeerId> {
        let trust = read(&self.trust);
        let mut peers: Vec<PeerId> = trust
            .members
            .keys()
            .chain(trust.discovered.keys())
            .cloned()
            .collect();
        peers.sort();
        peers
    }
}

impl Peers for AppPeers {
    fn discovery_secret(&self) -> Option<DiscoverySecret> {
        read(&self.trust).secret
    }
    fn allows(&self, key: &DeviceKey) -> bool {
        *key != self.own && !read(&self.trust).removed.contains(key)
    }
    fn known_key(&self, peer: &PeerId) -> Option<DeviceKey> {
        let trust = read(&self.trust);
        trust
            .members
            .get(peer)
            .or_else(|| trust.discovered.get(peer))
            .copied()
    }

    fn remember_discovered(
        &self,
        secret: DiscoverySecret,
        key: DeviceKey,
        address: SocketAddr,
    ) -> bool {
        let mut trust = write(&self.trust);
        if trust.secret != Some(secret) || key == self.own || trust.removed.contains(&key) {
            return false;
        }
        let peer = peer_id_of(&key);
        if !trust.members.contains_key(&peer) {
            if trust.discovered.len() >= 256 && !trust.discovered.contains_key(&peer) {
                return false;
            }
            trust.discovered.insert(peer.clone(), key);
        }
        self.remember_address(&peer, address);
        true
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

/// A replicator for `library` over the device's network.
fn library_replicator(
    library: &Library,
    network: &Network,
) -> Arc<Replicator<CatalogLog, LanNetwork>> {
    Arc::new(Replicator::new(
        LibraryId(library.info.library_id.0.clone()),
        Arc::new(library.replication_log()),
        network.lan.clone(),
    ))
}

/// Initial sync view models seeded from persisted last-synced timestamps.
/// Peers are marked unreachable until a sync succeeds in this session.
pub(crate) fn initial_device_sync(
    last_synced: &HashMap<PeerId, u64>,
) -> HashMap<String, DeviceSyncViewModel> {
    last_synced
        .iter()
        .map(|(peer, &at_ms)| {
            (
                peer.0.clone(),
                DeviceSyncViewModel {
                    progress: None,
                    last_synced_at_ms: Some(at_ms),
                    reachable: false,
                    problem: None,
                },
            )
        })
        .collect()
}

/// Serve and sync the open library, for as long as its session lives.
pub(crate) fn start_library_sync(
    state: &AppState,
    runtime: &Handle,
    commands: crate::CommandSender<crate::AppCommand>,
    initial_last_synced: HashMap<PeerId, u64>,
) {
    let Some(network) = &state.device.network else {
        return;
    };
    let replicator = library_replicator(&state.library, network);
    let server = AbortOnDrop(replicator.start_server());
    let mut activity = replicator.activity();
    let shown = state.clone();
    state.spawn_session_task(runtime, async move {
        let mut last_synced = initial_last_synced;
        while activity.changed().await.is_ok() {
            let current = activity.borrow_and_update().clone();
            let (sync, changed) = device_sync(&current, &mut last_synced);
            shown.publish_sync(sync);
            if changed {
                let forgotten = shown.sync_forgotten.lock().await;
                if !*forgotten {
                    let active = shown.active_peer_ids();
                    last_synced.retain(|peer, _| active.contains(&peer.0));
                    if let Err(error) = shown
                        .device
                        .store
                        .set_peer_last_synced(&shown.library.info.library_id, &last_synced)
                        .await
                    {
                        log::warn!("cannot remember peer last synced times: {error}");
                    }
                }
            }
        }
    });
    let state_for_task = state.clone();
    let peers = Arc::clone(&network.peers);
    let found = network.discovery.as_ref().map(Discovery::found);
    state.spawn_session_task(runtime, async move {
        let _server = server;
        run_sync_loop(state_for_task, peers, found, replicator, commands).await;
    });
}

/// `found`: the members discovery finds, when it runs.
async fn run_sync_loop(
    state: AppState,
    peers: Arc<AppPeers>,
    mut found: Option<broadcast::Receiver<PeerId>>,
    replicator: Arc<Replicator<CatalogLog, LanNetwork>>,
    commands: crate::CommandSender<crate::AppCommand>,
) {
    let library = &state.library;
    let own = library.device_id();
    let mut events = library.catalog.subscribe_commits();
    // Not after a round a failed download started: it would ask again, at
    // once, for what just failed.
    let mut covers_due = true;
    loop {
        if library
            .catalog
            .devices()
            .await
            .is_ok_and(|devices| !devices.iter().any(|d| d.id == own))
        {
            let _ = commands.dispatch(crate::AppCommand::LeaveLibrary);
            return;
        }
        let synced = sync_round(&state, &peers, &replicator).await;
        // After each sync the catalog lists the library's artwork. The
        // missing ones are asked for, whatever was missed meanwhile (an
        // edit received while closed, a member offline, a failed transfer).
        if synced && covers_due {
            if let Err(error) = crate::files::downloads::download_covers(&state).await {
                log::warn!("cannot request the covers: {error}");
            }
            // The same moment for the tags' tracks (ADR 0005).
            state.auto_download_wanted();
        }
        covers_due = true;
        let next_round = tokio::time::Instant::now() + SYNC_INTERVAL;
        // Until the next round: refresh the views when operations arrive
        // (pulled by the round, or pushed by a peer); a local change, a
        // member found at a new address, or a download failing with a
        // member, ends the wait early.
        loop {
            let change = tokio::select! {
                _ = tokio::time::sleep_until(next_round) => break,
                () = next_found(&mut found) => break,
                () = peers.sync_wanted.notified() => {
                    covers_due = false;
                    break;
                }
                () = peers.manual_sync_wanted.notified() => break,
                change = next_change(&mut events, own) => change,
            };
            let Some(mut change) = change else {
                return;
            };
            tokio::time::sleep(CHANGE_DELAY).await;
            loop {
                match events.try_recv() {
                    Ok(event) => change.add(&event, own),
                    // Operations were missed: any of them may have been any.
                    Err(broadcast::error::TryRecvError::Lagged(_)) => {
                        change.local = true;
                        change.remote = true;
                        change.covers = true;
                    }
                    Err(_) => break,
                }
            }
            if change.remote {
                if library
                    .catalog
                    .devices()
                    .await
                    .is_ok_and(|devices| !devices.iter().any(|d| d.id == own))
                {
                    let _ = commands.dispatch(crate::AppCommand::LeaveLibrary);
                    return;
                }
                refresh_members(&state).await;
                state.data_changed();
                // Tracks may have been tagged there.
                state.auto_download_wanted();
                if change.covers
                    && let Err(error) = crate::files::downloads::download_covers(&state).await
                {
                    log::warn!("cannot request updated artwork: {error}");
                }
            }
            if change.local {
                break;
            }
        }
    }
}

struct SyncingGuard<'a>(&'a AppState);

impl Drop for SyncingGuard<'_> {
    fn drop(&mut self) {
        self.0.publish_syncing(false);
    }
}

async fn sync_round(
    state: &AppState,
    peers: &AppPeers,
    replicator: &Replicator<CatalogLog, LanNetwork>,
) -> bool {
    state.publish_syncing(true);
    let _syncing = SyncingGuard(state);
    refresh_members(state).await;
    let mut synced = false;
    for peer in peers.sync_targets() {
        let result = tokio::time::timeout(SYNC_TIMEOUT, replicator.sync_with(&peer)).await;
        match result {
            Err(_) => log::warn!("sync with {peer} timed out"),
            Ok(Ok(report)) => {
                synced = true;
                if report.pulled > 0 || report.pushed > 0 {
                    log::info!(
                        "synced with {peer}: {} received, {} sent",
                        report.pulled,
                        report.pushed
                    );
                }
            }
            Ok(Err(error)) => log::warn!("sync with {peer} failed: {error}"),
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
pub(crate) async fn final_round(state: &AppState, deadline: Duration) -> usize {
    let Some(network) = &state.device.network else {
        return 0;
    };
    // The members after the removal: this device is no longer one of them.
    refresh_members(state).await;
    let targets = network.peers.sync_targets();
    if targets.is_empty() {
        return 0;
    }
    let replicator = library_replicator(&state.library, network);
    let mut syncs = tokio::task::JoinSet::new();
    for peer in targets {
        let replicator = Arc::clone(&replicator);
        syncs.spawn(async move {
            let result = replicator.sync_with(&peer).await;
            if let Err(error) = &result {
                log::warn!("last sync with {peer} failed: {error}");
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
/// `last_synced` remembers the last success of each peer across attempts
/// and restarts, since the activity only keeps the last outcome.
/// Returns the updated view map and whether `last_synced` changed.
fn device_sync(
    activity: &Activity,
    last_synced: &mut HashMap<PeerId, u64>,
) -> (HashMap<String, DeviceSyncViewModel>, bool) {
    let mut changed = false;
    let mut statuses = initial_device_sync(last_synced);
    for (peer, peer_activity) in activity {
        let mut problem = None;
        let mut reachable = false;
        if let Some(outcome) = &peer_activity.last {
            match &outcome.result {
                Ok(report) => {
                    if last_synced.insert(peer.clone(), outcome.at.0) != Some(outcome.at.0) {
                        changed = true;
                    }
                    reachable = true;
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
        statuses.insert(
            peer.0.clone(),
            DeviceSyncViewModel {
                progress,
                last_synced_at_ms: last_synced.get(peer).copied(),
                reachable,
                problem,
            },
        );
    }
    (statuses, changed)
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
    /// Track covers and tag images pushed by a peer between rounds are
    /// requested immediately.
    covers: bool,
}

impl Change {
    /// The loudness changes no view and can wait for the next round: it
    /// neither sends nor shows anything early (ADR 0007). Nor does an
    /// `Observed`, which only comes before the operation that matters.
    fn add(&mut self, commit: &CatalogCommit, own: tape_core::ops::DeviceId) {
        for operation in commit.operations.iter() {
            let bookkeeping = operation.kind.is_loudness()
                || matches!(
                    operation.kind,
                    tape_core::ops::OperationKind::Observed { .. }
                );
            if !bookkeeping {
                self.add_operation(operation, own);
            }
        }
    }

    fn add_operation(
        &mut self,
        operation: &tape_core::ops::Operation,
        own: tape_core::ops::DeviceId,
    ) {
        if operation.author() == own {
            self.local = true;
        } else {
            self.remote = true;
            self.covers |= matches!(
                operation.kind,
                tape_core::ops::OperationKind::RegisterTrack(tape_core::ops::NewTrack {
                    cover: Some(_),
                    ..
                }) | tape_core::ops::OperationKind::SetTrackField {
                    value: tape_core::ops::TrackValue::Cover { .. },
                    ..
                } | tape_core::ops::OperationKind::SetArtistImage { image: Some(_), .. }
                    | tape_core::ops::OperationKind::SetArtistBanner { image: Some(_), .. }
                    | tape_core::ops::OperationKind::SetTagField {
                        value: tape_core::ops::TagValue::Image { .. },
                        ..
                    }
            );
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

/// Wait for the next commit to the catalog. `None` when the catalog is
/// gone.
async fn next_change(
    events: &mut broadcast::Receiver<CatalogCommit>,
    own: tape_core::ops::DeviceId,
) -> Option<Change> {
    let mut change = Change::default();
    match events.recv().await {
        Ok(event) => change.add(&event, own),
        Err(broadcast::error::RecvError::Lagged(_)) => {
            change.local = true;
            change.remote = true;
            change.covers = true;
        }
        Err(broadcast::error::RecvError::Closed) => return None,
    }
    Some(change)
}

/// Reload the open library's member list into the network's trust, into
/// discovery (with the library's secret) and into the view.
pub(crate) async fn refresh_members(state: &AppState) {
    let Some(devices) = load_trust(&state.library, state.device.network.as_ref()).await else {
        return;
    };
    let own = state.device.identity.key();
    let views = devices
        .into_iter()
        .map(|device| DeviceViewModel {
            id: device.id.to_string(),
            peer: peer_id_of(&device.key).0,
            name: device.name,
            platform: device.platform,
            this_device: device.key == own,
            sync: DeviceSyncViewModel::default(),
        })
        .collect();
    state.publish_devices(views);
}

/// Reload `library`'s members into the network's trust and into discovery
/// (with the library's secret). Returns the members, `None` when they
/// cannot be read.
async fn load_trust(library: &Library, network: Option<&Network>) -> Option<Vec<Device>> {
    let devices = match library.catalog.devices().await {
        Ok(devices) => devices,
        Err(error) => {
            log::warn!("cannot read the library's devices: {error:?}");
            return None;
        }
    };
    if let Some(network) = network {
        let secret = match library.catalog.discovery_secret().await {
            Ok(secret) => secret,
            Err(error) => {
                log::warn!("cannot read library credential: {error}");
                return None;
            }
        };
        let removed = match library.catalog.removed_keys().await {
            Ok(keys) => keys,
            Err(error) => {
                log::warn!("cannot read removals: {error}");
                return None;
            }
        };
        {
            let mut trust = write(&network.peers.trust);
            if trust.secret != secret {
                trust.discovered.clear();
            }
            trust.secret = secret;
            trust.discovered.retain(|_, key| !removed.contains(key));
            trust.removed = removed;
        }
        network.peers.set_members(&devices);
        if let Some(discovery) = &network.discovery {
            discovery.set_library(secret, network.peers.sync_targets());
        }
    }
    Some(devices)
}

/// The first sync of a library just joined, with the member that invited
/// this device, before any session exists: nothing reacts to the batches
/// that arrive. Retried until it succeeds (the pages already appended are
/// kept, so a retry goes on from there): a failed attempt is shown with
/// `failed`, and the next one waits [`RETRY_DELAY`]. `progress` is called
/// with the running attempt's counts, `(received, to_receive)`.
///
/// Browsing views and search are built once after the sync succeeds.
pub(crate) async fn first_sync(
    library: &Library,
    network: &Network,
    inviter: &PeerId,
    progress: impl Fn(u64, u64),
    failed: impl Fn(AppError),
) -> Result<Option<u64>, AppError> {
    let replicator = library_replicator(library, network);
    let mut activity = replicator.activity();
    let syncs = async {
        loop {
            // The inviter was recorded as a member when the library was
            // created: the trust and discovery know it from here.
            load_trust(library, Some(network)).await;
            let sync = tokio::time::timeout(SYNC_TIMEOUT, replicator.sync_with(inviter));
            tokio::pin!(sync);
            let result = loop {
                tokio::select! {
                    result = &mut sync => break result,
                    Ok(()) = activity.changed() => {
                        let running = activity
                            .borrow_and_update()
                            .get(inviter)
                            .and_then(|peer| peer.running);
                        if let Some(running) = running {
                            progress(running.received, running.to_receive);
                        }
                    }
                }
            };
            let error = match result {
                // Operations held back would be missing from the library
                // opened: the clock is to be fixed first.
                Ok(Ok(report)) if !report.held.is_empty() => {
                    "changes are dated more than a day ahead of this device's clock; \
                     check the date and time of both devices"
                        .to_owned()
                }
                Ok(Ok(_)) => break,
                Ok(Err(error)) => error.to_string(),
                Err(_) => "the sync timed out".to_owned(),
            };
            log::warn!("first sync with {inviter} failed: {error}");
            failed(AppError::Failed(format!(
                "cannot sync the library: {error}"
            )));
            tokio::time::sleep(RETRY_DELAY).await;
        }
        activity
            .borrow_and_update()
            .get(inviter)
            .and_then(|peer| peer.last.as_ref())
            .map(|outcome| outcome.at.0)
    };
    library.catalog.fill_bulk(syncs).await.map_err(|error| {
        AppError::Failed(format!(
            "cannot finish building the library catalog: {error}"
        ))
    })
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
mod tests;
