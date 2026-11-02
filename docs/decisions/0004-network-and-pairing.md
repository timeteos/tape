# 0004: Network and pairing

Status: proposed

## Context

The replication protocol is done and talks to peers through the `Network`
trait of `tape-network`, which today only has a simulated implementation.
To sync two real devices we need:

- a real transport, where every request comes from a device the user paired;
- pairing: how a new device becomes trusted;
- addresses: how devices find each other;
- later, transfers of audio files, which on mobile must survive the app
  being suspended ([0003](0003-device-storage.md)).

ADR [0002](0002-crate-layout.md) planned separate `identity`, `discovery` and
`network` crates. This ADR revisits that.

## Decision

### 1. Crate layout

```text
crates/net/
  network/       tape-network      the Network trait, the simulated network, and the real one:
                                   identity, trusted peers, TLS transport, pairing, addresses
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
| `pairing_code` | encoding of the pairing code (IP + token), pure functions | no |
| `pairing` | the pairing ceremony over the transport | no |
| `addresses` | last known addresses of peers, local interfaces | no |

Nothing in it is platform specific. The heavy dependencies (TLS, HTTP)
sit behind a cargo feature, so
`tape-replication` and its tests only compile the trait and the simulation.

### 2. API

The `Network` trait stays as it is, with two changes:

- **`PeerId` becomes a public key** (the SHA-256 of the device's public key,
  32 bytes, shown as a short base32 string), instead of a free string. A
  peer's id is then proven by the TLS handshake: `Incoming::from()` is a
  verified identity, never a claim.
- **`peers()` lists trusted peers currently reachable**, not every device
  on the network.

Everything else is concrete API of `LanNetwork`, not trait methods, because
only the app calls it:

```rust
impl LanNetwork {
    pub async fn start(identity: Identity, trust: Arc<dyn TrustStore>,
                       addresses: Arc<dyn AddressBook>) -> Result<Self, NetworkError>;

    /// "Add a device": returns the code to show (`XXXX-XXXX`), then waits
    /// for one device to join with it.
    pub async fn invite(&self, library: LibraryId) -> Result<Invitation, NetworkError>;
    /// "Join a library" on the new device, with the code typed by the user.
    pub async fn join(&self, code: &str) -> Result<Joined, PairingError>;
}

pub trait TrustStore: Send + Sync {
    fn libraries_shared_with(&self, peer: &PeerId) -> Vec<LibraryId>;
}

/// Last known addresses of peers, kept by the app in the config store.
pub trait AddressBook: Send + Sync {
    fn get(&self, peer: &PeerId) -> Vec<SocketAddrV4>;
    fn set(&self, peer: &PeerId, addresses: Vec<SocketAddrV4>);
}
```

Pairing is tested over the real transport on localhost (fast, no network
needed). Protocols keep being tested over the simulation.

### 3. Identity, pairing and addresses

**Identity.** Each device generates an ECDSA P-256 key pair once and keeps
it in its config store, next to its device id, with the same rule: redrawn
when the data directory turns up on another machine. P-256 rather than
Ed25519 because platform HTTP stacks must verify it (see 4), and iOS's
does not handle Ed25519 certificates well. The device id of the operations
becomes derived from the public key (its first 8 bytes of hash), so a device
has one identity instead of two that must change together.

**Who is trusted: library members, replicated (decided).** Trust is
transitive: a device paired with any member is trusted by all of them.
Pairing is done for a library ("add a device to this library"), and the
members of a library are recorded in the library itself, with merge rules
like the rest ([`docs/operations.md`](../operations.md)):

- `AddDevice { key, name }`: written by the member that ran the pairing,
  and by the creator of the library for itself;
- `RenameDevice { device, name }`: last writer wins;
- `RemoveDevice { device }`: "this phone was lost", from any member, or
  "leave this library" from the device itself. Removal wins over anything
  concurrent and is permanent for that key: a device that comes back resets
  its identity (new key) and is paired again.

Consequences: pairing once with any member is enough, every other member
learns the new device at its next sync; removing a device reaches everyone
the same way; and the trust store is a query on the libraries
(`tape-app` implements `TrustStore`). A device accepts a TLS connection
from any key that is a member of at least one of its libraries, and the
replication server checks the library of each request (already in every
message).

**The pairing code.** The inviting device shows a code of 8 characters
that carries both its local address and a one-time token, so the joining
device needs no discovery and the user types a single thing:

```text
[25 bits: private IPv4 address][15 bits: random token]  =  40 bits  =  8 characters
```

- **Address:** any private IPv4 address (RFC 1918), encoded as its offset
  in the three ranges laid end to end: `10.0.0.0/8` from 0,
  `172.16.0.0/12` from 16,777,216, `192.168.0.0/16` from 17,825,792. That
  is 17,891,328 addresses, 25 bits, with no assumption on the subnet mask.
  Other addresses (public, link-local, IPv6) cannot be encoded.
- **Token:** the remaining bits, from a cryptographically secure generator.
- **Text:** Crockford Base32 (5 bits per character, no `I L O U`,
  case-insensitive; `O` is read as `0`, `I` and `L` as `1`), fixed length,
  shown as `XXXX-XXXX`. Separators are ignored when typed.
- **Port:** fixed, the same one the device uses for everything else, so it
  is not in the code.
- **Length:** 8 characters by default; the encoding supports 8 to 12 (15
  to 35 token bits) if 8 turns out too weak.
- **Several interfaces:** the inviter picks the private address of the
  interface that carries its default route, and lets the user choose when
  there are several (Wi-Fi and Ethernet, a VPN).

**Why 15 bits of token are enough.** The token is never sent: both devices
use the code as the password of SPAKE2 (a password-authenticated key
exchange). Someone listening learns nothing they can test offline; someone
impersonating a device gets one guess per attempt. The inviter accepts 3
attempts per code (a typo should not force a new code), so an attacker
present on the network during those minutes succeeds with probability
3 / 32,768. Without SPAKE2, sending the token in clear, the code would
protect nothing against an attacker on the same network.

**The ceremony.**

```text
laptop (member)                                 phone (joining)
"Add a device" -> shows K7Q2-9XMD               "Join a library" -> types K7Q2-9XMD
listens on the fixed port                       decodes 192.168.1.20 and the token
                          <------ TLS connection (certificates not checked yet)
                SPAKE2 on the code, bound to the TLS session
                (each side proves it knows the code and sees the same
                 two certificates: no one sits in the middle)
sends library id + name            ------>
                          <------  sends device name
writes AddDevice(phone, its key) to the library
                          <------  creates the library locally and syncs on
                                   the same connection: the whole log, then
                                   files on demand
```

The code expires after 5 minutes, after 3 failed attempts, or once used.
It is never logged. Incoming pairing attempts are rate-limited.

**Finding each other afterwards.** IP addresses change (DHCP), so after
pairing devices find each other through what they already know, without
discovery:

- each device remembers the last addresses of its peers (`AddressBook`, in
  its config store; addresses are facts of the local network, not
  replicated);
- when two devices connect, each tells the other its current addresses and
  the last addresses it knows of their common peers. A device whose address
  changed is found again as soon as it reaches any peer that did not move;
- if every address changed at once, the user shows a code on one device and
  types it on the other, as for pairing: for a device that is already a
  member, the code only carries the address.

mDNS can be added later behind `AddressBook` if addresses turn out to
change too often in practice.

**Does the code differ per platform?** No. Transport, pairing and reading
the local interfaces (`getifaddrs`) are the same Rust code on desktop,
Android and iOS. What differs is permissions: on iOS a local-network prompt
(Info.plist), on recent Android versions a local-network permission
(manifest). Pairing no longer needs multicast, so neither Android's
multicast lock nor iOS's multicast entitlement.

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

What is platform specific in the end: the `Downloader` implementation and
permissions.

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
- **mDNS discovery** (devices announce themselves, the joining device picks
  the inviter from a list). More moving parts, multicast is filtered by
  many Wi-Fi networks, and it differs per platform: Android needs a
  multicast lock, iOS an entitlement Apple must grant (or its Bonjour API).
  The code carries the address instead.
- **Sending the token in clear** over the connection. An attacker on the
  network can intercept it or sit in the middle; SPAKE2 costs nothing more
  to the user.
- **A QR code.** Convenient on phones, useless between two desktops; it can
  carry the same code later.
- **Comparing a short string on both screens** (as Bluetooth does). Needs
  both devices in front of the user and relies on them actually comparing.

## Open questions

- **Over the internet: Tailscale, later.** Local network only for now
  (decided). Tailscale looks cheap to support: devices of a tailnet reach
  each other directly at stable `100.64.0.0/10` addresses, so the transport
  needs no change. The code only has to encode that range too: appended
  after `192.168.0.0/16` (offset 17,891,328), the four ranges total
  22,085,632 addresses, still within 25 bits, and existing codes keep
  their meaning.
- **Networks where devices cannot reach each other** (guest Wi-Fi with
  client isolation, firewalls): pairing fails with a clear message; nothing
  in this design works around it.
- **Joining a large library**: the whole log is sent at the first sync
  (about 2 MB for 10,000 tracks). A database snapshot can come later if
  that is too slow.

## Consequences

- Replaces the `identity` and `discovery` crates planned in 0002; there is
  no discovery.
- Adds `AddDevice`, `RenameDevice` and `RemoveDevice` to
  `docs/operations.md`.
- `PeerId` changes type; the simulation derives keys from node names.
