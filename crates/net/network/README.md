# tape-network

The transport every protocol crate talks through (replication, tickets), and
the real network behind it: identity, TLS, pairing, discovery and HTTP routing.

This file explains how the pieces fit. The decisions and the exact formats are
in the ADRs, which stay the reference:

- [ADR 0004](../../../docs/decisions/0004-network-and-pairing.md): network,
  pairing, discovery; message formats, labels, limits.
- [ADR 0001](../../../docs/decisions/0001-operation-log-and-replication.md):
  memberships (`AddDevice`, `RemoveDevice`), the library secret
  (`InitializeDiscoverySecret`), how two devices sync.
- [ADR 0005](../../../docs/decisions/0005-downloads.md): tickets and downloads.
- [ADR 0002](../../../docs/decisions/0002-crate-layout.md): where this crate
  sits.

## Who owns what

| Part | Owner | Role |
|---|---|---|
| `Network` trait, `Protocol`, `Incoming` | this crate | `request`, `ping`, `listen`, and a watch of reachable peers. Protocol crates see nothing else. |
| `sim` | this crate | An in-memory `Network` for tests: links cut and healed, requests and responses lost or duplicated, with seeded probabilities (`SimRng`). |
| `lan::LanNetwork` (feature `lan`) | this crate | The real `Network`: one TCP port given by the OS, TLS 1.3, three kinds of connections. |
| `lan::Peers` trait | implemented by the app | What the network asks about the open library: its secret, known keys, whether a key is allowed, addresses. |
| `discovery::Discovery` | this crate | mDNS announcements and the probes of unknown members, over a per-platform transport. |
| `pairing`, `pairing_code` | this crate | Invitations, the code a user types, the SPAKE2 exchange. |
| `files::Tickets` trait | implemented by `tape-transfer` | Whether a download token is good for a file. |
| Payloads | protocol crates | The network transports request bodies without interpreting protocol payloads. |

The network does not own the membership log. It asks `Peers` each time it needs to
authorize a request, so the answer follows the open library: the app refreshes its `Peers`
from the catalog on every sync round and when operations arrive.

## Three things called identity

They are easy to confuse, and the design depends on keeping them apart.

| Name | What it is | Lifetime | Who sees it |
|---|---|---|---|
| **Device key** (`DeviceKey`) | The compressed public half of the device's P-256 signing key. The **peer id** (`PeerId`) is the first 8 bytes of its BLAKE3 hash, in hex. | The device's. The same in all its libraries. | Only a peer that already proved the library secret, or the pairing code. |
| **Membership id** (`DeviceId`) | A random number naming one membership of one library. Operations carry it. Not derived from the key. | One membership: pairing again draws a new one. | Members, through the log. Never used by the network to authenticate. |
| **TLS certificate** | A self-signed certificate over a key generated for one connection. | One connection. | Anyone who connects. It says nothing about the device. |

The log links the first two: `AddDevice` records a membership id with a device
key. The certificate is linked to neither.

## The library secret

Each library has one random 32-byte secret (`DiscoverySecret`), drawn when the
library is created and never changed. A joining device receives it in the
pairing welcome and stores it in the same write as its own membership, so a
catalog that has a membership also has the secret, even after a crash.

The secret does two jobs:

- **Discovery**: it keys the mDNS names, so only members recognize each other.
- **Sync access**: a peer that proves it may sync, under any signed key that is
  not removed locally.

So it is a credential, protected like the private key: never logged, never
announced, sent only inside an authenticated encrypted channel.

It never rotates because a rotation strands whoever was offline: finding the
others needs the new secret, which needs a sync, which needs finding them.

## One port, three kinds of connections

Every connection is TLS 1.3 with a fresh server certificate and no client
certificate. ALPN chooses what happens next.

```mermaid
flowchart TD
    C["TCP connection"] --> T["TLS 1.3<br/>fresh server certificate<br/>no client certificate"]
    T --> A{"ALPN"}
    A -->|"tape/2"| S["Secret proofs,<br/>then signed device keys"]
    S --> H2["HTTP/2: protocol requests and ping<br/>authorization asked again on every request"]
    A -->|"tape-pair/3"| P["SPAKE2 on the code,<br/>then signed device keys"]
    P --> W["Pairing frames,<br/>one welcome"]
    A -->|"http/1.1 or none"| D["HTTP/1.1:<br/>ticket downloads only"]
    A -->|"anything else"| X["Closed"]
```

What each side learns, and when:

| Connection | An outsider who connects learns | A secret holder learns | Our device key is sent |
|---|---|---|---|
| Sync (`tape/2`) | That the port speaks TLS. The server stays silent until it has checked a proof. | The server's device key. | As server: after the client proved the secret. As client: after the server proved the secret **and** the key we dialed. |
| Pairing (`tape-pair/3`) | No device identity without the code; a checked wrong guess uses one of three attempts. | (does not apply) | After both sides confirmed the code. |
| Tickets (`http/1.1`) | No device identity. The HTTP endpoint is visible; a download needs a valid token. | The same. | Never. |

## A sync connection

```mermaid
sequenceDiagram
    participant C as Client (dials B)
    participant S as Server
    C->>S: TLS 1.3, ALPN tape/2
    Note over C,S: Both derive the exporter: 32 bytes only this TLS session has
    C->>S: HMAC(secret, "client membership" + exporter)
    Note over S: Wrong tag: close, having sent nothing
    S->>C: HMAC(secret, "server membership" + exporter)
    S->>C: Device key + signature("server identity" + exporter)
    Note over C: Is it B's key? Is it allowed?<br/>If not: close. Our key was never sent.
    C->>S: Device key + signature("client identity" + exporter)
    Note over S: Allowed? Unknown keys are, removed keys are not
    C->>S: HTTP/2 requests
    Note over S: Allowed? and same secret? asked again on every request
```

**The exporter binding.** TLS can export bytes derived from a session's keys:
both ends compute the same 32 bytes, no other session does. Every tag and
signature covers them, so a proof is good for one connection only. Each message
also covers a label naming who speaks (`client membership`,
`server identity`, ...), so a proof cannot be sent back to its author.

**TLS authenticates nothing here.** The certificate is throwaway; the client
only checks that the handshake is correctly signed. Membership and identity come
from the application proofs, which is why the certificate can be anonymous.

**Authorization** is two questions asked of `Peers`:

1. Does the connection prove the secret of the library open *now*?
2. Is the key allowed? The app answers no for this device's own key and for
   keys that have removed memberships and no active one. Any other key is
   allowed, known or not.

Both are asked when the connection opens and again on every request, so a
removal or a library switch takes effect on connections already open (the
answer is `403`; the client drops its cached connection). A key unknown to the
log is allowed on purpose: the member may simply not have received its
`AddDevice` yet.

A device that connects to us tells us its listening port in a header. We
remember that address only if we already know its key.

## Pairing

A member shows a 12-character code: a private IPv4 address, the listening port
and a 19-bit token. The new device connects to that address.

```mermaid
sequenceDiagram
    participant J as Joiner
    participant I as Inviter
    J->>I: TLS 1.3, ALPN tape-pair/3
    J->>I: SPAKE2 message
    I->>J: SPAKE2 message
    Note over J,I: Both derive a key from the code
    J->>I: HMAC(key, "joiner" + exporter)
    Note over I: Counts as an attempt. Wrong: refused.
    I->>J: HMAC(key, "inviter" + exporter)
    I->>J: Signed inviter key
    J->>I: Signed joiner key, device name
    Note over I: The app writes AddDevice, then accepts
    I->>J: Welcome: library id, name and secret, the two membership ids
```

SPAKE2 turns the short code into a strong key without sending it: someone
listening cannot test guesses offline, and someone connecting gets three guesses
in five minutes. The confirmation tags cover the exporter, so a device in the
middle, which holds two different TLS sessions, cannot relay them.

The joiner then creates its catalog with its membership and the secret, records
the inviter as a member, and syncs like any other member.

Discovery plays no part: the code carries the address.

## Finding members again

Addresses are hints. Every process gets a new port, and DHCP changes the rest.
Remembered addresses are tried first; discovery supplies new ones.

Each device announces the open library over mDNS as `_tape._tcp`, under a name
made of a random nonce and `HMAC(secret, nonce, its peer id)`, truncated. To
anyone without the secret, two announcements of one device look unrelated. The
nonce is drawn again at start, on a library switch and when the device's IPv4
addresses change.

```mermaid
flowchart TD
    B["Beacon seen: nonce, tag, addresses"] --> K{"Tag matches a<br/>known peer id?"}
    K -->|"yes"| R["Remember the addresses"]
    R --> F["Report the peer as found"]
    K -->|"no, well formed"| P["Probe an address"]
    P --> Q{"Server proved the secret<br/>and signed a key?"}
    Q -->|"no"| W["Retry later:<br/>30 s, doubling to 10 min"]
    Q -->|"yes"| V{"Key matches the tag?<br/>Library, beacon and<br/>address still current?<br/>Key allowed?"}
    V -->|"no"| Z["Drop the result"]
    V -->|"yes"| M["Remember the key<br/>while the library is open"]
    M --> F
    F --> Y["The app starts a sync round:<br/>normal sync, pinned to that key"]
```

A **probe** is the start of a sync connection, stopped early: the prober proves
the secret, reads the server's signed key, and closes without sending its own.
It exists for one case: a member whose key is not in our log, so its beacon
matches nobody we know.

A beacon is never trusted. A recognized one only yields an address, and the
sync handshake then checks the key. A probed one must give a key that produces
the beacon's tag.

The probe worker sleeps until something changes: a beacon, the library, a probe
finishing, or the next retry time. At most 4 probes run at once, on at most 4
addresses per beacon, among at most 256 remembered beacons. Beacons never tried
go before retries.

A key found by a probe is kept in memory only, for the open library, until the
log brings its membership.

**One state, two transports.** Everything above is the same code on every
platform. Only the transport that carries the announcements differs, behind a
small private `Transport` trait chosen by `DiscoveryConfig`: `mdns-sd` on
desktop and Android, the system's Bonjour on iOS. Both feed the same state: an
instance resolved to addresses at a port, an instance gone, this device's
addresses changed. Why iOS differs, and how each works:
[ADR 0004](../../../docs/decisions/0004-network-and-pairing.md), section 6.

## Downloads

Platform downloaders (WorkManager, background `URLSession`) speak plain HTTPS
and cannot run the proofs above. So a file is fetched in two steps:

1. On the authenticated sync connection, the downloader's device asks for a
   **ticket** (`POST /p/tape.tickets/1`, `tape-transfer`'s protocol) and gets a
   token.
2. The platform downloader fetches `GET /t/<token>/<blob>` over HTTP/1.1. The
   token is the authorization; `Tickets` decides whether it is good.

HTTP/1.1 connections reach that route and nothing else. Since anyone can open
one, they are cheap: one request each, 16 at once, dropped when the reader
stalls for 30 seconds.

## Worked examples

**A missed removal, then everyone restarts.** Laptop, phone and tablet share a
library. While the phone is off, the laptop removes the tablet. Later the laptop
and the phone both restart, on new ports and maybe new addresses: no remembered
address works. The secret did not change, so the phone recognizes the laptop's
beacon (the laptop is in its log), learns its address, syncs, and receives the
removal. With a secret rotated at removal, the phone would announce and listen
under the old secret and never meet the laptop again.

**Two members who never heard of each other.** The laptop pairs the phone and
goes offline. The desktop, a member that was offline all along, pairs the
tablet. Phone and tablet now share a secret, but neither has the other's
`AddDevice`. On the same Wi-Fi, the tablet sees a beacon matching nobody,
probes it, gets the phone's signed key, checks it against the beacon, and
syncs with the phone pinned to that key. The phone accepts the tablet as a
secret holder with an unknown key. The sync exchanges both memberships.

**A stale address.** We remember the phone at `192.168.1.20:41873`. That
address now belongs to:

- *a device outside the library*: it receives one membership tag, valid for
  that connection only. It cannot answer with a valid tag, so we close;
- *the tablet, another member*: it proves the secret and signs its own key.
  That is not the key we dialed, so we close before sending ours. The tablet
  learns that a secret holder connected, not which one.

Either way the next address is tried.

**A replay.** Someone records a whole sync handshake and replays the client's
messages on a new connection. The new session has another exporter, so the tag
does not verify and the server stays silent. Sending a client's tag back to it
fails too: the server's tag covers a different label. A recorded signed key is
bound to its session the same way.

## Accepted limits

The full list, with reasons, is in
[ADR 0004](../../../docs/decisions/0004-network-and-pairing.md), "Known limits".
The ones to keep in mind when reading the code:

- **Removal is friendly, not a defense.** A removed device keeps the secret.
  It still recognizes beacons, and under a new key it would be an unknown secret
  holder, which is allowed. Members are trusted, and operations are not signed.
- **A removed device may never learn it was removed.** Members that know refuse
  its key, which also blocks the sync that would deliver the removal. It wipes
  its copy only if the operation reaches it. There is no notification protocol.
- **A hostile member can forge the secret's initialization** with an earlier
  version, since the lowest version wins
  ([ADR 0001](../../../docs/decisions/0001-operation-log-and-replication.md),
  `InitializeDiscoverySecret`).
- **A library switch revokes requests, not sockets.** Every request is refused
  at once, but open connections and their entries in the reachable peers may
  stay until the connections close.
- **mDNS still shows something.** `_tape._tcp` says that Tape runs here, the
  port is the same for the life of the process, and on waking up on another
  network the old name can be announced for a while (on iOS, as long as the
  app stays suspended).
- **A download ticket can be stolen** by someone in the middle, because
  platform downloaders check no certificate. File hashes protect what is kept,
  not the token ([ADR 0005](../../../docs/decisions/0005-downloads.md),
  section 6).
- **Local network only.** IPv4, multicast reachable, the library open on both
  sides. No relay, no internet rendezvous.

## Where the code is

| File | Holds |
|---|---|
| `src/lib.rs` | `Network`, `Protocol`, `Incoming`, `NetworkError`. |
| `src/sim.rs` | The simulated network. |
| `src/lan.rs` | `LanNetwork`, `Peers`, ALPN routing, HTTP/2 requests, the authorization checks. |
| `src/auth.rs` | The membership and identity proofs, shared by sync and pairing. |
| `src/tls.rs` | TLS configurations with throwaway certificates; the ALPN names. |
| `src/identity.rs` | The permanent key, peer ids, signing and verifying a proof. |
| `src/pairing.rs`, `src/pairing_code.rs` | Invitations and the exchange; the code's encoding. |
| `src/discovery.rs`, `src/discovery/probe.rs` | Beacons and their recognition; the probe schedule. |
| `src/discovery/mdns.rs`, `src/discovery/bonjour.rs` | The two transports: mdns-sd, and `dns_sd` (Apple platforms only). |
| `src/files.rs` | The ticket download route. |

## Tests

- `src/pairing_code/tests.rs`: the encoding (ranges, lengths, typing mistakes).
- `src/identity/tests.rs`: keys survive storage, certificates carry them.
- `src/auth/tests.rs`: outsider privacy under every ALPN, fresh TLS identities,
  stale-address privacy (wrong secret and wrong member), replay and reflection
  refused, open connections revoked on removal or library switch.
- `src/pairing/tests.rs`: the invitation state under interleaved exchanges
  (attempts shared by concurrent guesses, one claim, a replaced, cancelled
  or expired invitation), and expiry.
- `src/discovery/tests.rs`: names recognized only with the right secret and by
  members, malformed names ignored; the state without the network: a member
  reported once per new address, announcements seen before the secret or the
  member arrived, library switches, removals.
- `src/discovery/probe.rs` (its `tests` module): the probe schedule in simulated
  time: loss, reordered results, backoff, fairness, late results after a
  library switch, a removal or an address change.
- `tests/lan.rs` (feature `lan`, over localhost): requests both ways, devices
  that are not trusted refused, also on a connection already open, an impostor
  at a known address refused, callers remembered at their listening port; pairing with the right code,
  wrong codes and the attempt limit, declining, no invitation, nobody listening.
- `tests/anonymous.rs` (feature `lan`): HTTP/1.1 connections reach only ticket
  downloads, and only a few are served at once.
- `tests/discovery.rs` (feature `lan`, real mDNS on loopback and a private
  port): two members find each other's address. On macOS, the same through
  Bonjour under a private service type (`_tape-test._tcp`), on the machine's
  real interfaces.
- `src/discovery/tests.rs` also renews a name over real mDNS (and Bonjour on
  macOS): the other member sees the new name and loses the old one.

## Does not

- know what a payload means: protocol crates own their messages and encoding;
- discover devices to pair with: the pairing code carries the address;
- decide who is a member: the app answers through `Peers`, from the log;
- reach devices outside the local network.
