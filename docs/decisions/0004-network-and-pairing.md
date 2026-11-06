# 0004: Network and pairing

Status: accepted; transport, pairing and both mobile downloaders are implemented
([0005](0005-downloads.md)). Peer address exchange remains pending. iOS LAN
permission declarations and prompt support are implemented; real-iPhone validation
of Rust mDNS and the need for Apple's multicast entitlement remain open.

## Context

The replication protocol talks to peers through the `Network` trait of
`tape-network`, which, when this was decided, only had a simulated
implementation.
To sync two real devices we need:

- a real transport, where every request comes from a device the user paired;
- pairing: how a new device becomes trusted;
- addresses: how devices find each other;
- later, transfers of audio files, which on mobile must survive the app
  being suspended ([0003](0003-device-storage.md)).

Separate `identity`, `discovery` and `network` crates were planned at
first; this ADR puts them in one crate (section 1).

## Decision

### 1. Crate layout

```text
crates/net/
  network/       tape-network      the Network trait, the simulated network, and the real one:
                                   identity, trusted peers, TLS transport, pairing, addresses
  replication/   tape-replication  unchanged
  transfer/      tape-transfer     downloading files: tickets, peers in turn, checking (0005)
  downloader/    tape-downloader   the Downloader trait, compiled per platform (0005)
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
| `sim` | simulated network | no |
| `identity` | this device's key pair and certificate | no |
| `lan` | `LanNetwork`: TLS over TCP, HTTP/2 (and HTTP/1.1 for ticket downloads, 0005), implements `Network`; the `Peers` trait (trusted keys and addresses, implemented by the app) | no |
| `tls` | TLS configuration and certificate checks (private) | no |
| `pairing_code` | encoding of the pairing code (IP + port + token), pure functions | no |
| `pairing` | the pairing ceremony over the transport; the local addresses to put in a code | no |
| `discovery` | finding members again on the local network: mDNS announcements only members recognize | permissions (see below) |

Nothing in it is platform specific apart from permissions. The heavy dependencies (TLS, HTTP)
sit behind a cargo feature, so
`tape-replication` and its tests only compile the trait and the simulation.

### 2. API

The `Network` trait is what protocols need from the network, specified in
[0009](0009-replication-protocol.md), section 6. `LanNetwork` implements it;
on the real network:

- **A peer's id is the hash of its public key** (16 hex digits). It is
  proven by the TLS handshake: `Incoming::from()` is a verified identity,
  never a claim. It is not the device id its operations carry, which is
  per library (below).
- **`peers()` lists peers with an open authenticated connection**, not
  every device on the network. Only trusted peers can open one, but a peer
  removed from the library may stay listed until its connection closes; its
  requests are refused meanwhile, since trust is checked on each request.

Everything else is concrete API of `LanNetwork`, not trait methods, because
only the app calls it:

```rust
impl LanNetwork {
    pub async fn start(identity: Identity, peers: Arc<dyn Peers>, config: LanConfig)
        -> Result<Self, LanError>;

    /// "Add a device": the code to show (`invitation.code.to_display()`),
    /// and the devices that proved it (`invitation.requests`), which the app
    /// adds to the library before accepting them.
    pub fn invite(&self, library: InvitedLibrary, inviter_name: &str, address: Ipv4Addr)
        -> Result<Invitation, PairingError>;
    /// "Join a library" on the new device, with the code typed by the user.
    pub async fn join(&self, code: &str, device_name: &str) -> Result<Joined, PairingError>;
}

/// Implemented by the app: the members of its libraries, and the addresses
/// it remembers (config store).
pub trait Peers: Send + Sync + 'static {
    fn trusted_key(&self, peer: &PeerId) -> Option<DeviceKey>;
    fn addresses(&self, peer: &PeerId) -> Vec<SocketAddr>;
    fn remember_address(&self, peer: &PeerId, address: SocketAddr);
}
```

Pairing is tested over the real transport on localhost (fast, no network
needed). Protocols keep being tested over the simulation.

### 3. Identity, pairing and addresses

**Identity.** Each device generates an ECDSA P-256 key pair once and keeps
it in its config store, with a fingerprint of its machine: redrawn when the
data directory turns up on another machine. P-256 rather than Ed25519
because platform HTTP stacks must complete a TLS handshake with it (see 4),
and iOS's does not handle Ed25519 certificates well.

The key is the device on the network, the same for all its libraries. The
**device id** its operations carry is another thing: drawn at random each
time the device becomes a member of a library, recorded with the key by
`AddDevice`. A device removed from a library and paired again comes back
under a new device id, with the same key, so it never reuses an operation
id it wrote before (the reason is in
[0009](0009-replication-protocol.md), "Device id"), and its other
libraries are not touched.

**Who is trusted: library members, replicated (decided).** Trust is
transitive: a device paired with any member is trusted by all of them.
Pairing is done for a library ("add a device to this library"), and the
members of a library are recorded in the library itself, with merge rules
like the rest ([0009](0009-replication-protocol.md)):

- `AddDevice { device, key, name }`: written by the member that ran the
  pairing (it draws the new device id), by the joining device for that
  member, and by the creator of the library for itself;
- `RenameDevice { device, name }`: last writer wins;
- `RemoveDevice { device }`: "this phone was lost", from any member, or
  "leave this library" from the device itself. Removal wins over anything
  concurrent and is permanent for that device id, not for the key: the
  device may be paired again, under a new device id.

A key is trusted by a library while it has a member row there.

**Every member has every right.** The devices of a library belong to one
user or one group (a family): any member may write any operation,
including adding or removing a device, and operations are not signed. A
member trusts what another member relays.

Consequences: pairing once with any member is enough, every other member
learns the new device at its next sync; removing a device reaches everyone
the same way; and the trust store is a query on the libraries
(`tape-app` implements `Peers`). For now a device syncs only the library
it has open, so it accepts connections from the members of that library;
trust is checked on every request, so a removed device is refused at once,
even on an open connection. The replication server checks the library of
each request (already in every message).

**The pairing code.** The inviting device shows a code of 12 characters
that carries its local address, listening port and a one-time token, so the joining
device needs no discovery and the user types a single thing:

```text
[25 bits: private IPv4 address][16 bits: port][19 bits: random token] = 60 bits = 12 characters
```

- **Address:** any private IPv4 address (RFC 1918), encoded as its offset
  in the three ranges laid end to end: `10.0.0.0/8` from 0,
  `172.16.0.0/12` from 16,777,216, `192.168.0.0/16` from 17,825,792. That
  is 17,891,328 addresses, 25 bits, with no assumption on the subnet mask.
  Other addresses (public, link-local, IPv6) cannot be encoded.
- **Token:** the remaining bits, from a cryptographically secure generator.
- **Text:** Crockford Base32 (5 bits per character, no `I L O U`,
  case-insensitive; `O` is read as `0`, `I` and `L` as `1`), fixed length,
  shown as `XXXX-XXXX-XXXX`. Separators are ignored when typed.
- **Port:** the OS allocates a free TCP port when the app binds port `0`.
  The full nonzero 16-bit port is carried in the code. Discovery also
  advertises the actual port, so members can find each other after restart.
- **Length:** exactly 12 characters, with 19 token bits. Old 8–12 character
  codes without a port are incompatible; regenerate invitations and update
  both apps together. Existing library memberships do not change.
- **Several interfaces:** the inviter picks the private address of the
  interface that carries its default route, and lets the user choose when
  there are several (Wi-Fi and Ethernet, a VPN).

**Why 19 bits of token are enough.** The token is never sent: both devices
use the code as the password of SPAKE2 (a password-authenticated key
exchange). Someone listening learns nothing they can test offline; someone
impersonating a device gets one guess per attempt. The inviter accepts 3
attempts per code (a typo should not force a new code), so an attacker
present on the network during those minutes succeeds with probability
3 / 524,288. Without SPAKE2, sending the token in clear, the code would
protect nothing against an attacker on the same network.

**The ceremony.**

```text
laptop (member)                                 phone (joining)
"Add a device" -> shows XXXX-XXXX-XXXX          "Join a library" -> types XXXX-XXXX-XXXX
listens on an OS-assigned port                  decodes the local IP, port and token
                          <------ TLS connection (certificates not checked yet)
                SPAKE2 on the code, bound to the TLS session
                (each side proves it knows the code and sees the same
                 two certificates: no one sits in the middle)
                          <------  sends device name
draws the phone's device id,
writes AddDevice(that id, its key, its name)
(and RemoveDevice of the phone's previous id
 if it was a member already)
sends library id + name, its own   ------>
name and device id, the phone's
device id
                          <------  creates the library locally (replacing a
                                   copy it kept from a previous membership),
                                   writes AddDevice for the laptop, and
                                   syncs: the whole log, then files on
                                   demand
```

The code expires after 5 minutes, after 3 failed attempts, or once used.
It is never logged. Incoming pairing attempts are rate-limited.

**Finding members again.** To the protocol a member is its key, whatever
its address: the laptop and the phone synced at home, then at the office,
then over a cable, are the same two members throughout. Addresses are only
where to knock, and the network layer finds them again on its own:

1. **Remembered addresses first.** Each device remembers the last
   addresses of its peers (`Peers`, kept in its config store: addresses are
   facts of a local network, not replicated). Every request carries the
   port its sender listens on, so a device that calls us is remembered at
   an address we can call back. If only one side moved, the other still
   reaches it, and both are up to date again.
2. **Discovery when they are all stale** (both moved, a new network). Each
   device announces itself over mDNS / DNS-SD as an instance of
   `_tape._tcp`, and listens for the others' announcements. A member that
   recognizes one remembers its addresses and syncs at once.
3. **TLS proves the key** at every connection, as always: an announcement
   only says where a member might be.

The announcement must not identify the device to everyone else on the
network: a fixed name (its key, its id, its host name) would let anyone
follow a phone from the café to the office. So each library has a
**discovery secret**, 32 random bytes in its log (`SetDiscoverySecret` in
[0009](0009-replication-protocol.md)), and a device announces itself under

```text
instance name = hex(nonce | HMAC-SHA256(secret, "tape discovery" | nonce | peer id)[..8])
host name     = tape-<hex(nonce)>.local.
```

with a fresh random 8-byte nonce each time it announces: at start, when
the secret changes, and when the device's IPv4 addresses change (it left
or joined a network), so that a laptop moved without restarting does not
carry one name from home to the office. Members try the tag against each member they know (a
handful of HMACs); to everyone else two announcements of one device look
like two unrelated devices. The secret grants nothing: it is not a
credential, only a way to be discreet.

- **One secret per library, not per pair:** with transitive trust a tablet
  added by the phone has never paired with the laptop, so a secret
  exchanged at pairing would not cover it. In the log it reaches every
  member through normal sync, and a joining device gets it at its first
  sync.
- **Rotated when a device is removed:** the member that removes a device
  writes a new secret in the same batch; the removed device no longer
  receives the log, so it can no longer recognize the members.
- **Only the open library is announced** (only the open library syncs).
- **Same local network only.** Two devices on different networks (phone on
  4G, laptop at home) cannot find each other this way: that is the
  Tailscale question below.
- **Not implemented yet:** when two devices connect, each could tell the
  other the last addresses it knows of their common peers, which helps
  where multicast is filtered.

**Does the code differ per platform?** No. Transport, pairing and reading
the local interfaces (`getifaddrs`) are the same Rust code on desktop,
Android and iOS. What differs is permissions: on iOS a local-network prompt
(Info.plist), on recent Android versions a local-network permission
(manifest). Pairing needs no multicast. Discovery does:

- desktop: the Rust implementation (`mdns-sd`) as is;
- Android: the same, but most phones drop multicast packets unless the app
  holds a Wi-Fi `MulticastLock`, taken by the Kotlin side while the app
  runs;
- iOS: raw multicast sockets need an entitlement Apple must grant, Bonjour
  (`NWBrowser` / `NWListener`) does not. If needed, the platform announces
  and browses with Bonjour, and Rust keeps building and recognizing the
  names (`beacon_name`, `recognize`).
  The current implementation uses Rust mDNS with a native local-network prompt;
  real-iPhone tests must establish whether the multicast entitlement is required.
  It has not been requested; a native Bonjour replacement is not implemented.

### 4. Files: one server, tickets for downloads

Rust decides, the platform only carries bytes while the app is suspended.
The details are in [0005](0005-downloads.md).

- **Everything speaks HTTP over TLS, on one server and one port.** A
  protocol request is `POST /p/tape.replication/2` with the binary message
  as body, on a connection where both sides present a certificate made
  from their device key and check the other's against the trust store.
- **Files are downloaded with a ticket**, on every platform. System
  downloaders (background `URLSession` on iOS, WorkManager on Android)
  cannot present our client certificate, so Rust first asks the peer, over
  the authenticated connection, for a ticket: a token valid a few hours for
  a list of blobs. Then each file is `GET /t/<token>/<blob>`, over TLS
  without a client certificate; such connections reach nothing else. The
  desktop downloads the same way, so that it tests what mobile uses.
- **The platform part is one trait**, `Downloader` in `tape-downloader`,
  compiled per platform: it takes jobs (a URL and a destination) and
  reports when each ends. Choosing the peer, retrying, checking the file's
  hash and recording it in the storage stay in Rust, the same everywhere.
- **The server's certificate is not checked** by downloaders, for now:
  the hash check means an impersonator cannot make us keep a wrong file,
  only read the ticket's files ([0005](0005-downloads.md), section 6).

What is platform specific in the end: the `Downloader` implementations and
permissions.

## Alternatives considered

- **QUIC (quinn) instead of TCP + TLS.** Multiplexing and connection
  migration, but platform downloaders cannot speak it, so files would
  need a second server anyway.
- **iroh** (QUIC with public-key addressing, hole punching, relays). The
  natural choice if devices must sync over the internet, not only on the
  local network; same objection for background downloads.
- **Noise (snow) over TCP.** Small and simple for Rust-to-Rust, but no
  platform HTTP client speaks it.
- **Trust per device, kept locally** (each device has its own list of
  paired keys). Simpler, but every pair of devices must pair directly, and
  a lost phone must be removed on every device.
- **mDNS discovery for pairing** (devices announce themselves, the joining
  device picks the inviter from a list). More moving parts, multicast is
  filtered by many Wi-Fi networks, and it differs per platform: Android
  needs a multicast lock (held for the process by
  `crates/net/network/android/`, acquired by the mobile bridge), iOS an entitlement Apple must grant (or its
  Bonjour API). The code carries the address instead. mDNS is used only to
  find members again, as a fallback after remembered addresses.
- **Announcing the device id in clear** (or the key) to find members again:
  simpler, needs no secret, but lets anyone on a network follow a device
  from one network to the next.
- **A secret per pair of devices**, exchanged at pairing: does not cover
  members added by someone else (transitive trust), and cannot be rotated
  when a device is removed.
- **Scanning the subnet** on the default port: works where multicast is
  filtered, but slow on large subnets and noisy; may be added as a last
  resort.
- **Sending the token in clear** over the connection. An attacker on the
  network can intercept it or sit in the middle; SPAKE2 costs nothing more
  to the user.
- **A QR code.** Convenient on phones, useless between two desktops; it can
  carry the same code later.
- **Comparing a short string on both screens** (as Bluetooth does). Needs
  both devices in front of the user and relies on them actually comparing.

## Known limits

- **Waking up on another network can show the previous name there,
  briefly.** The mDNS library notices new addresses before we do and
  announces the current name on them once, before the fresh one replaces
  it. Moving while awake (the old address goes first) is covered.
- **A removal reaches each member when it syncs.** A member that was off
  (a phone with a flat battery, a laptop shut) when a device was removed
  still accepts that device until it learns the removal. Nothing can warn
  a device that is off.

## Open questions

- **The device's private key is stored in clear** in its config database,
  like the rest of the app's data. A platform keystore (Android Keystore,
  macOS Keychain) would protect it from other apps; not done.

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

## Implementation

- `tape-network` (feature `lan`): `identity`, `lan`, `tls`, `pairing`,
  `pairing_code`; tested over localhost (`tests/lan.rs`), including
  untrusted devices, an impostor at a known address, wrong codes and the
  attempt limit; `discovery` is tested without the network (recognition,
  rotation, reporting a member only at a new address) and over real mDNS on
  loopback and a private port (`tests/discovery.rs`). `tape-replication/tests/lan.rs` pairs two devices and
  replicates over the real network.
- `tape-app` (`src/sync.rs`): the device's key in the config store, each
  library's global id, `Peers` from the members of the open library;
  `InviteDevice` / `JoinLibrary`; each open library syncs with its members
  at once, every 30 s, after local changes and when discovery finds a
  member. Tests run two apps that pair and exchange edits, then restart
  both on new ports and find each other again through discovery.
- Desktop: "Join a library" on the setup screen; devices, "Add a device"
  and "Remove" in the library info. It asks the OS for a free port by default; `--port` can override
  this for diagnostics, and `--offline` disables networking.

## Consequences

- No `identity` or `discovery` crate: both are modules of `tape-network`;
  discovery is used only to find members again.
- Membership is replicated: `AddDevice`, `RenameDevice`, `RemoveDevice` and
  `SetDiscoverySecret` are operations ([0009](0009-replication-protocol.md),
  section 3).
- `PeerId` changes type; the simulation derives keys from node names.
