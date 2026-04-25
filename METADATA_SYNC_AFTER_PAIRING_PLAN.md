# Metadata Sync After Pairing Plan

## Goal

When a new device submits a valid pairing code, the app should immediately run a metadata-only sync with the remote library.

The user-facing flow should be:

1. Existing library device opens `Add new device`.
2. Existing device generates a pairing code and advertises itself through mDNS.
3. New device discovers the existing device and submits the code.
4. Pairing succeeds.
5. New device starts metadata sync automatically.
6. Library projections refresh.
7. UI shows `Connected` instead of staying on a placeholder state.

Audio files must not be downloaded during this flow. This sync is only for catalog metadata operations.

## Current State

Implemented:

- `tape-replication` has mDNS discovery.
- `tape-replication` has a short-lived TCP pairing endpoint.
- `tape-app` starts discovery and receives `PeerFound` / `PeerLost`.
- `tape-app` submits pairing codes through `ReplicationManager::submit_pairing_code`.
- `Replicator::sync_once` already performs bidirectional metadata operation sync over `TcpJsonTransport`.

Not implemented:

- `ReplicationManager::sync_metadata` currently returns a placeholder error.
- `ReplicationManager` does not own or receive the local catalog/store, so it cannot call `Replicator::sync_once`.
- The pairing response does not currently give the client a replication server address, only the pairing endpoint address.
- `tape-app` does not persist a paired peer as an app-level peer view/state.
- `tape-app` does not refresh library surfaces after pairing.

## Required Design Decision

Pairing and metadata sync need two network endpoints:

- Pairing endpoint: short-lived TCP endpoint that validates the 6-character code.
- Replication endpoint: long-lived TCP endpoint that serves `Hello`, `PushOperations`, `PullOperations`, and `FetchBlob`.

Do not reuse the pairing endpoint for metadata sync unless it is intentionally upgraded to serve replication requests. The simpler implementation is:

- Keep pairing endpoint separate.
- Start a replication TCP server in `tape-app` or `tape-replication`.
- Advertise the replication server address/port in the pairing response.

## Recommended Target Shape

### `tape-replication`

Add the replication endpoint to paired peer data.

```rust
pub struct PairedPeer {
    pub node_id: NodeId,
    pub device_id: DeviceId,
    pub device_name: String,
    pub pairing_address: SocketAddr,
    pub replication_address: SocketAddr,
}
```

If keeping compatibility is preferred, keep `address` but define it as the replication address and add `pairing_address`:

```rust
pub struct PairedPeer {
    pub node_id: NodeId,
    pub device_id: DeviceId,
    pub device_name: String,
    pub address: SocketAddr, // replication address
    pub pairing_address: SocketAddr,
}
```

Add replication server lifecycle to `ReplicationManager`.

```rust
impl<Store> ReplicationManager<Store> {
    pub async fn start_replication_server(
        &self,
        catalog: Arc<CatalogEngine<Store>>,
    ) -> Result<ReplicationServerHandle, ReplicationError>;

    pub async fn sync_metadata<Store>(
        &self,
        catalog: &CatalogEngine<Store>,
        peer: &PairedPeer,
    ) -> Result<SyncSummary, ReplicationError>
    where
        Store: CatalogStore;
}
```

The exact generic placement can differ, but the manager must be able to:

- create `TcpJsonTransport::connect(peer.replication_address)`;
- create `Replicator::new(local_node_id, transport)`;
- call `replicator.sync_once(catalog).await`.

### Pairing Payload

Extend `PairingIdentity` with the local replication address or port.

```rust
pub struct PairingIdentity {
    pub node_id: NodeId,
    pub device_id: DeviceId,
    pub device_name: String,
    pub replication_address: SocketAddr,
}
```

Extend the pairing response payload:

```rust
struct PairedPeerPayload {
    node_id: String,
    device_id: String,
    device_name: String,
    replication_address: String,
}
```

When the server accepts a pairing code, it returns the replication endpoint of the accepting device.

## `tape-app` Changes

### Bootstrap

`AppController::bootstrap` should start the local replication TCP server after catalog creation.

Suggested owner:

- `tape-app` owns lifecycle because it already owns the catalog instance and runtime.
- `tape-replication` owns the server implementation.

Add fields to `AppController`:

```rust
pub(crate) replication_server: ReplicationServerHandle,
```

The server handle should abort/stop when dropped.

### After Pairing Success

In `crates/tape-app/src/controller/replication.rs`, replace the current placeholder success branch:

```rust
self.state.replication.connect.phase = ConnectLibraryPhase::Connected;
self.state.replication.connect.message =
    Some("Pairing accepted. Metadata sync is not wired yet.".to_owned());
```

with:

1. Store the paired peer in controller state.
2. Publish `ConnectLibraryPhase::Syncing`.
3. Run metadata sync.
4. Refresh library rows, albums, artists, tracklist lookup, and library info.
5. Publish `ConnectLibraryPhase::Connected`.

Pseudo-flow:

```rust
match paired_peer {
    Ok(peer) => {
        self.stop_library_discovery_task();
        self.mark_peer_syncing(&peer);
        self.state.replication.connect.phase = ConnectLibraryPhase::Syncing;
        self.state.replication.connect.message = Some("Synchronizing metadata...".to_owned());

        let summary = self.replication.sync_metadata(&self.catalog, &peer).await;

        match summary {
            Ok(summary) => {
                self.refresh_library_rows().await?;
                self.refresh_album_rows().await?;
                self.refresh_artist_rows().await?;
                self.refresh_tracklist_preview().await?;
                self.mark_peer_available(&peer, summary);
                self.state.replication.connect.phase = ConnectLibraryPhase::Connected;
                self.state.replication.connect.message =
                    Some("Library metadata synchronized.".to_owned());
            }
            Err(error) => {
                self.mark_peer_error(&peer, &error);
                self.fail_connect_library(error.message);
            }
        }
    }
}
```

This can be synchronous inside the controller command handler for the first implementation. Later it should become a background task event so the command loop does not block during network sync.

## View Model Updates

Keep using `ReplicationViewModel`.

On sync start:

- `connect.phase = Syncing`
- add/update active task:
  - `kind = ReplicationTaskKind::SyncMetadata`
  - `state = Running`
  - `peer_id = Some(...)`
  - message: `Synchronizing metadata`

On success:

- `connect.phase = Connected`
- task `Completed`
- peer status `Available`
- message includes pushed/pulled counts if useful.

On failure:

- `connect.phase = Failed`
- task `Failed`
- peer status `Error`
- `last_error = Some(error.message)`

## Peer Persistence

Current store has `PeerReplicationState`, but it tracks clocks, not full pairing identity.

For the first slice, it is acceptable to keep paired peer identity only in memory.

Next persistence slice should add a store-level paired peer record:

```rust
pub struct PairedPeerRecord {
    pub peer_node_id: NodeId,
    pub peer_device_id: DeviceId,
    pub device_name: String,
    pub last_replication_address: String,
    pub paired_at_unix_ms: i64,
}
```

Do not overload `PeerReplicationState` with address/device-name fields unless the store layer intentionally merges “known peer” and “sync clock” concepts.

## Files To Touch

Likely files:

- `crates/tape-replication/src/discovery/pairing.rs`
- `crates/tape-replication/src/discovery/types.rs`
- `crates/tape-replication/src/manager.rs`
- `crates/tape-replication/src/lib.rs`
- `crates/tape-replication/src/tests.rs`
- `crates/tape-app/src/app_shell.rs`
- `crates/tape-app/src/controller/mod.rs`
- `crates/tape-app/src/controller/replication.rs`
- `crates/tape-app/src/controller/refresh.rs`
- `crates/tape-app/src/tests.rs`

If the implementation adds persistent paired peers:

- `crates/tape-store/src/lib.rs`
- `crates/tape-store/README.md`

## Tests

### `tape-replication`

Add tests for:

- pairing response includes replication address;
- `ReplicationManager::sync_metadata` calls `Replicator::sync_once` and transfers operations;
- bidirectional metadata sync through the manager;
- failed connection returns a useful error with the target address.

Use loopback TCP listeners in tests. Do not require mDNS for normal unit tests.

### `tape-app`

Add tests for:

- successful pairing transitions `PeerFound -> Pairing -> Syncing -> Connected`;
- successful sync refreshes library view from remote metadata;
- failed sync transitions to `Failed` and sets `last_error`;
- `publish_if_changed` republishes `library`, `library_info`, `replication`, and `status` after sync.

## Logging

Keep the current terminal logs while this is being built:

- pairing server endpoint;
- discovered peer address;
- pairing accepted/rejected;
- sync start with peer node/address;
- sync success summary;
- sync failure with address and error.

Use the existing prefixes:

- `[tape-replication]`
- `[tape-app]`

Later, replace `eprintln!` with a real tracing/logging layer.

## First Implementation Slice

1. Start a local replication TCP server for each app instance.
2. Include the replication server address in pairing responses.
3. Implement `ReplicationManager::sync_metadata` using `TcpJsonTransport` and `Replicator::sync_once`.
4. Call `sync_metadata` immediately after successful pairing.
5. Refresh app projections and publish `Connected`.
6. Add loopback tests for manager sync and app pairing-sync transitions.

