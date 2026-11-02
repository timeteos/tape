# 0004: Network, pairing and discovery

Status: proposed

## Context

The replication protocol is done and talks to peers through the `Network`
trait of `tape-network`, which today only has a simulated implementation.
To sync two real devices we need:

- a real transport, where every request comes from a device the user paired;
- pairing: how a new device becomes trusted;
- discovery: how devices find each other's addresses;
- later, transfers of audio files, which on mobile must survive the app
  being suspended ([0003](0003-device-storage.md)).

ADR [0002](0002-crate-layout.md) planned separate `identity`, `discovery` and
`network` crates. This ADR revisits that.

## Decision

### 1. Crate layout

```text
crates/net/
  network/       tape-network      the Network trait, the simulated network, and the real one:
                                   identity, trusted peers, TLS transport, pairing, discovery
  replication/   tape-replication  unchanged
  transfer/      tape-transfer     later: audio files (server routes, Rust client,
                                   Downloader trait for platform background downloads)
```

Identity, pairing and transport live in one crate because pairing is the
only moment two devices talk without being authenticated yet. In one crate
that unauthenticated channel stays private: the public API can open a
connection to a trusted peer, or run the pairing ceremony, and nothing else.
Split in several crates, the transport would have to export it.

Modules of `tape-network`:

| Module | What | Platform specific |
|--------|------|-------------------|
| `lib.rs` | `Network` trait, `PeerId`, `Protocol`, errors | no |
| `sim` | simulated network (exists) | no |
| `identity` | this device's key pair and certificate | no |
| `trust` | `TrustStore` trait: is this key trusted, for which libraries | no (implemented by the app) |
| `transport` | `LanNetwork`: TLS over TCP, HTTP/2, implements `Network` | no |
| `pairing` | the pairing ceremony over the transport | no |
| `discovery` | `Discovery` trait; mDNS implementation | the implementation, on iOS (see 3) |

The heavy dependencies (TLS, HTTP, mDNS) sit behind a cargo feature, so
`tape-replication` and its tests only compile the trait and the simulation.

### 2. API

The `Network` trait stays as it is, with two changes:

- **`PeerId` becomes a public key** (the SHA-256 of the device's public key,
  32 bytes, shown as a short base32 string), instead of a free string. A
  peer's id is then proven by the TLS handshake: `Incoming::from()` is a
  verified identity, never a claim.
- **`peers()` lists trusted peers that discovery currently sees**, not every
  device on the network.

Everything else is concrete API of `LanNetwork`, not trait methods, because
only the app calls it:

```rust
impl LanNetwork {
    pub async fn start(identity: Identity, trust: Arc<dyn TrustStore>,
                       discovery: Arc<dyn Discovery>) -> Result<Self, NetworkError>;

    /// "Add a device": shows `invitation.code` (and a QR code of
    /// `invitation.to_qr()`), waits for one device to join.
    pub async fn invite(&self, library: LibraryId) -> Result<Invitation, NetworkError>;
    /// "Join a library" on the new device.
    pub async fn join(&self, code: &str, hint: Option<SocketAddr>)
        -> Result<Joined, PairingError>;
}

pub trait TrustStore: Send + Sync {
    fn libraries_shared_with(&self, peer: &PeerId) -> Vec<LibraryId>;
}

pub trait Discovery: Send + Sync {
    /// Announce this device (and whether it is inviting).
    fn announce(&self, announcement: Announcement);
    /// Devices currently seen on the local network.
    fn seen(&self) -> watch::Receiver<BTreeMap<PeerId, Seen>>;
}
```

Pairing is tested over the real transport on localhost (fast, no network
needed). Protocols keep being tested over the simulation.

### 3. Identity, pairing and discovery

**Identity.** Each device generates an ECDSA P-256 key pair once and keeps
it in its config store, next to its device id, with the same rule: redrawn
when the data directory turns up on another machine. P-256 rather than
Ed25519 because platform HTTP stacks must verify it (see 4), and iOS's
does not handle Ed25519 certificates well. The device id of the operations
becomes derived from the public key (its first 8 bytes of hash), so a device
has one identity instead of two that must change together.

**Who is trusted: library members, replicated.** Pairing is done for a
library ("add a device to this library"). The members of a library are
recorded in the library itself, as two new operations:

- `AddDevice { key, name }`: written by the member that ran the pairing;
- `RemoveDevice { key }`: "this phone was lost", from any member. Removal
  wins over a concurrent addition, like other deletions.

Consequences: pairing once with any member is enough, every other member
learns the new device at its next sync; removing a device reaches everyone
the same way; and the trust store is a query on the libraries
(`tape-app` implements `TrustStore`). A device accepts a TLS connection
from any key that is a member of at least one of its libraries, and the
replication server checks the library of each request (already in every
message).

**The pairing ceremony.** The inviting device shows a code; the joining
device enters it (or scans it). The code is short, so it must not be
guessable offline: the two devices run SPAKE2 (a password-authenticated key
exchange) on it, which gives an attacker on the network one guess per
attempt, and the inviter accepts a single attempt per code.

```text
laptop (member)                                phone (joining)
"Add a device" -> code 482-913, QR             "Join a library" -> types the code
announces "inviting" on mDNS        <-------   finds the inviter (or QR address)
             SPAKE2 on the code, then over the resulting key:
sends its public key, library id + name ---->
                                     <-------  sends its public key, device name
both confirm the exchange (key confirmation)
writes AddDevice(phone) to the library
                                     <-------  creates the library locally, syncs:
                                               the whole log, then files on demand
```

The code expires after 5 minutes or one attempt. The QR code carries the
code plus the inviter's address and key, so a phone that scans it skips
discovery and typing.

**Discovery.** mDNS / DNS-SD, service `_tape._tcp.local`, announcing the
port, the peer id and an "inviting" flag. Devices that are not members of a
common library are ignored, except a device that is inviting while this one
joins. Discovery is only a hint: peers' last known addresses are remembered,
and the QR code carries one.

**Does the code differ per platform?** Only discovery, and only on iOS:

| | Desktop | Android | iOS |
|---|---|---|---|
| Transport (TLS/TCP) | Rust | Rust | Rust |
| Pairing | Rust | Rust | Rust |
| Discovery | Rust (mDNS) | Rust (mDNS), plus a multicast lock taken from Kotlin; NsdManager if that proves unreliable | native (Network.framework Bonjour): raw multicast needs an entitlement Apple must grant |
| Permissions | none | local network permission on recent versions (manifest) | local network prompt (Info.plist) |

The UI differs (QR scanning on phones), but the ceremony does not.

### 4. Background downloads: keeping the common code maximal

Rust decides, the platform only carries bytes while the app is suspended.

- **Everything speaks HTTP.** The transport is HTTP/2 over TLS: a protocol
  request is `POST /p/tape.replication/1` with the binary message as body,
  an audio file is `GET /blob/<id>` with range requests. One server, in
  Rust, on every device.
- **Rust clients use mutual TLS**: both sides present a certificate made
  from their device key, each checks the other's key against the trust
  store.
- **Platform downloaders get a ticket.** Background downloads are done by
  the system: background `URLSession` on iOS (HTTP only, outside the app's
  process), WorkManager on Android. Those cannot present our client
  certificate easily, so Rust first asks the peer, over the authenticated
  connection, for a ticket: a URL valid a few hours for a list of blobs.
  The platform downloader gets the URL, the peer's key to pin, and a
  destination; nothing else.
- **The platform part is one small trait**, `Downloader` in `tape-transfer`:
  `start(url, pinned_key, destination) -> id`, progress, completion. When a
  download completes, Rust checks the file's hash and registers it in the
  storage. Queueing, priorities, retries, choosing the peer and verifying
  files stay in Rust.
- **On Android it may not even differ**: a WorkManager worker runs in the
  app's process and can call the Rust client directly, as a foreground
  service with a notification (Android limits how long such data transfers
  may run per day). The `Downloader` trait leaves that choice open.

What is platform specific in the end: the `Downloader` implementation,
discovery on iOS, and permissions.

## Alternatives considered

- **QUIC (quinn) instead of TCP + TLS.** Multiplexing and connection
  migration, but platform downloaders cannot speak it with our pinned keys,
  so files would need a second server anyway.
- **iroh** (QUIC with public-key addressing, hole punching, relays). The
  natural choice if devices must sync over the internet, not only on the
  local network; same objection for background downloads.
- **Noise (snow) over TCP.** Small and simple for Rust-to-Rust, but no
  platform HTTP client speaks it.
- **Trust per device, kept locally** (each device has its own list of
  paired keys). Simpler, but every pair of devices must pair directly, and
  a lost phone must be removed on every device.
- **A 6-digit code without SPAKE2.** Brute-forced offline in a second from a
  recorded exchange.
- **Comparing a short string on both screens** (as Bluetooth does). Needs
  both devices in front of the user and relies on them actually comparing.

## Open questions

- **Local network only, or also over the internet?** This ADR assumes the
  local network. Syncing from a phone on mobile data needs relays or hole
  punching (iroh), which changes the transport choice.
- **Is iOS a target?** If not, discovery is the same Rust code everywhere.
- **Joining a large library**: the whole log is sent at the first sync
  (about 2 MB for 10,000 tracks). A database snapshot can come later if
  that is too slow.

## Consequences

- Replaces the `identity` and `discovery` crates planned in 0002, and the
  pairing half of `discovery`.
- Adds `AddDevice` / `RemoveDevice` to `docs/operations.md`.
- `PeerId` changes type; the simulation derives keys from node names.
