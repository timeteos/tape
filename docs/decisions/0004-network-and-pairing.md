# 0004. Network and pairing

- Status: Accepted; implemented in `tape-network` with feature `lan`.
  On iOS, discovery goes through Bonjour (section 6) and needs no multicast
  entitlement; it is tested through Bonjour on macOS, and a check on a real
  iPhone remains to be done.

## Context

Members must find each other after arbitrary offline periods and restarts.
Remembered addresses are hints: every process binds an OS-assigned port.
Rotating a discovery secret strands an offline member: discovery needs the
new secret, which needs a sync, which needs discovery. Permanent TLS
certificates also defeat anonymous discovery: anyone can probe the advertised
port and follow the certificate's key across networks.

## Decision

### 1. Ownership and API

`tape-network` owns identity, TLS, pairing, discovery and HTTP routing.
Replication owns the operation exchange ([0001](0001-operation-log-and-replication.md));
tickets and file authorization belong to [0005](0005-downloads.md).
The crate layout is in [0002](0002-crate-layout.md).

`Network` supplies requests, listeners, ping and reachable peers.
`Incoming::from()` is a proven identity: the first eight bytes of BLAKE3 of
the compressed P-256 public key, rendered as 16 hex digits.
This permanent key differs from the random device id of each library membership
([0001](0001-operation-log-and-replication.md), “Device id”).

The app implements `Peers`: the open library's secret, known keys and address
hints, and whether a key is allowed. A connection proves the secret and the
device key. Unknown keys are allowed; keys with removed memberships and no
active membership are denied. An active membership permits a re-paired key.
The same authorization, including the connection's library secret, is checked
on every HTTP request. Switching or closing the library revokes authorization
on existing connections; their sockets and reachable entries may remain until
closed, and outgoing caches are discarded on reuse. Removal propagation and
membership rows are specified in 0001.

This permits a member that missed `AddDevice` to sync with the new device
without reaching their inviter. A known-member-only rule would recreate the
discovery deadlock at authentication.

### 2. One library credential

A library has one random 32-byte discovery secret for its lifetime. Its creation
and persistence are specified in [0001](0001-operation-log-and-replication.md),
`InitializeDiscoverySecret`. Pairing includes it in the welcome so the joiner
can authenticate its first sync, even if it restarts first.

The secret is a credential, protected like the device private key: never logged,
never announced, exchanged only inside authenticated encrypted channels.
Knowing it permits sync under an unknown signed key; removal is friendly, not
a defense against a hostile former member choosing another key.

### 3. TLS conceals identity; application proofs authenticate

All connections use TLS 1.3 over TCP, with a fresh self-signed P-256 server
certificate for each connection and no client certificate. The certificate
contains no permanent device fields. TLS verifies the server's handshake
signature but does not establish membership. Client certificates would provide
no additional authentication: the application proofs already authenticate both
sides, so omitting them removes a key generation and verifier per connection.
Fresh server configurations prevent a certificate or resumption state from
identifying the process when it changes networks.

ALPN routes the encrypted channel:

| ALPN | Before application traffic | Application |
|---|---|---|
| `tape/2` | secret proofs, then signed device keys | HTTP/2 |
| `tape-pair/3` | SPAKE2, confirmation, then signed device keys | pairing frames |
| `http/1.1` or absent | none | ticket downloads only |

Unknown ALPNs are refused. Anonymous HTTP/1.1 never reaches sync or pairing.

For sync, both sides derive 32 bytes with TLS exporter label
`EXPORTER-tape-sync-2`, without context. The membership proofs are full
HMAC-SHA256 tags keyed by the library secret over the ASCII role label followed
by those exporter bytes. Role labels are `client membership` and
`server membership`. The server sends nothing until it verifies the client
tag. No library id or peer id precedes the proofs.

Identity messages are 129 bytes: a 65-byte SEC1 uncompressed P-256 point,
then a 64-byte fixed-width ECDSA-P256-SHA256 signature. The signed message is
`server identity` or `client identity` followed by the exporter bytes.
The receiver verifies the signature before deriving the compressed device key.
Different exporter labels separate pairing and sync. Different role labels
prevent reflection; fresh exporters prevent replay across TLS sessions.

```mermaid
sequenceDiagram
    participant C as Client
    participant S as Server
    C->>S: TLS 1.3, fresh server certificate, ALPN tape/2
    C->>S: HMAC(secret, client membership | exporter)
    Note over S: Verify before disclosing identity
    S->>C: HMAC(secret, server membership | exporter)
    Note over C: Verify membership
    S->>C: Public key + signature(server identity | exporter)
    Note over C: Verify signature, expected dialed key, local removal status
    C->>S: Public key + signature(client identity | exporter)
    Note over S: Verify signature and local removal status
    C->>S: HTTP/2 requests
    Note over S: Recheck credential and removal status on every request
```

A stale or forged address can therefore receive only a session-specific
membership tag, with no client certificate. Even a different member answering there
cannot make the client reveal its permanent identity.

Handshake and sync authentication have bounded timeouts and concurrency.
HTTP/2 connections are pinged every 20 seconds and dropped after a 10-second
missed response. Ticket connections have separate concurrency and write limits.

### 4. Pairing

Both desktop and mobile can invite and remove members, view members and their
sync status, and leave the library; desktop can also create libraries, while
mobile joins existing ones with a pairing code. A phone hosting an invitation
must stay in the foreground while waiting for the joiner, because it is the
side listening on the local network. Pairing from a phone on real Android and
iOS hardware remains to be validated.

The invitation code is 12 Crockford Base32 characters, displayed
`XXXX-XXXX-XXXX`: 25 bits of private IPv4 address, 16 bits of nonzero listening
port, 14 random token bits and a 5-bit check digit over GF(2^5). The three RFC 1918
ranges are concatenated to encode the address. Separators and case are ignored;
O means 0, I and L mean 1. The check digit catches every single-character typo
and adjacent transposition locally before dialing. IPv6, public and link-local
addresses cannot be encoded.

SPAKE2 uses Ed25519Group, the normalized full code as password, and identities
`tape inviter` (side A) and `tape joiner` (side B).
Confirmation tags are HMAC-SHA256 keyed by the SPAKE2 shared key over
`joiner` or `inviter` followed by 32 exporter bytes from
`EXPORTER-tape-pairing`, without context.
No permanent key is exchanged until both confirmation tags have been checked.
Then the same identity proof format as sync is used, inviter first.
SPAKE2 authenticates the session; the signatures prove possession of the keys.

```mermaid
sequenceDiagram
    participant J as Joiner
    participant I as Inviter
    J->>I: TLS 1.3, fresh server certificate, ALPN tape-pair/3
    J->>I: SPAKE2 B
    I->>J: SPAKE2 A
    J->>I: HMAC(shared key, joiner | exporter)
    Note over I: Reserve attempt, verify, consume invitation
    I->>J: HMAC(shared key, inviter | exporter)
    I->>J: Signed inviter key
    J->>I: Signed joiner key, device name
    Note over I: App records AddDevice before accepting
    I->>J: Library id/name/secret, inviter name/id, joiner id
    J->>I: Normal authenticated sync
```

Pairing frames have a little-endian u16 length, at most 4096 bytes.
The welcome contains three u16-length UTF-8 strings (library id, library name,
inviter name), two little-endian u64 device ids (inviter, joiner), and the
32-byte secret. Identity proofs use their fixed size, without a frame prefix.
An invitation expires after five minutes, three checked guesses, or one success.
Concurrent attempts share that budget. An active guess succeeds with probability
at most 3 / 16,384; passive traffic gives no offline code test.

The inviter uses the default route's private IPv4 address; selecting a different
interface in the UI remains unimplemented.

### 5. Finding members again

Remembered addresses are tried first, but they are not required to survive.
The listener lives while the app is in the foreground. A phone that leaves it
closes the listening socket (the system reclaims it during suspension anyway)
and withdraws its announcement; coming back binds a new listener on an
OS-assigned port, announces that port under a fresh name and syncs at once.
Leaving also cancels an open invitation (its code names the closed port).
Established connections are left alone. The port advertised everywhere (the
request header, discovery, pairing codes) is the current one. Desktop never
leaves the foreground.
Every request advertises its sender's listening port so a peer can be called
back. mDNS/DNS-SD advertises `_tape._tcp.local.` with:

```text
instance = hex(nonce | HMAC-SHA256(secret, "tape discovery" | nonce | peer id)[..8])
host     = tape-<hex(nonce)>.local.
```

The nonce is eight random bytes, renewed at startup, when switching libraries,
on returning to the foreground and on IPv4 address changes. Only the open library is announced.
Members try the tag against known peer ids, remember recognized addresses,
and start sync. A newer member can recognize an older one even if the older
one missed its addition; incoming authentication accepts that unknown key.
Beacons only suggest addresses: the subsequent proofs authenticate them.

Two devices paired through different offline members can know neither key.
For unrecognized, well-formed beacons, a bounded worker performs the existing
sync handshake only through the server's signed identity, then closes without
sending its own identity. It verifies that the returned key matches the beacon's
HMAC, checks the current library and removal policy, remembers the key temporarily,
and triggers normal sync with that expected key pinned. The log then supplies its
membership. Switching libraries clears temporary keys; late responses from another
library, withdrawn beacons or changed addresses are discarded.

The worker wakes on beacon/library changes, probe completion or the next retry
deadline. There is no periodic idle wakeup. Four probes can run concurrently,
with four addresses per beacon. Failures back off from 30 seconds, doubling up to
ten minutes; changed beacons or addresses are tried immediately. Untried candidates
precede retries; oldest deadlines go first. The existing 256-beacon bound also
bounds scheduling state. Probes share the normal connection timeout.

```mermaid
sequenceDiagram
    participant D as Discoverer
    participant U as Unknown member
    U-->>D: Nonce + HMAC beacon
    D->>U: Fresh TLS, client membership proof
    U->>D: Server membership proof, signed server key
    D->>U: Close without client identity
    Note over D: Check key against beacon and current library/removals
    D->>U: Normal sync pinned to discovered key
```

Peer address exchange and internet rendezvous are not implemented.

### 6. Discovery transport per platform

Beacon names, recognition, probing and renewal are the same Rust code everywhere.
Only the mDNS/DNS-SD transport differs. It announces a beacon name, random host
and listening port; reports resolved instances with IPv4 addresses and port, and
removals; and signals non-loopback IPv4 address changes so the name is renewed.

| Platform | Transport | Platform requirement |
|---|---|---|
| Desktop, Android | `mdns-sd`: its own UDP multicast sockets on port 5353, IPv4 interfaces; answers for the random host itself; reports address changes | Android: a Wi-Fi multicast lock held by Kotlin |
| iOS | Bonjour: mDNSResponder through the `dns_sd` C API of libSystem | `NSBonjourServices` (`_tape._tcp`) and `NSLocalNetworkUsageDescription` |

iOS refuses an app's own multicast sockets unless it has Apple's restricted
`com.apple.developer.networking.multicast` entitlement, which Tape does not have:
no mDNS packet left a real iPhone running `mdns-sd`. Bonjour needs only the two
Info.plist keys ([TN3179](https://developer.apple.com/documentation/technotes/tn3179-understanding-local-network-privacy)).
Its first browse triggers the local network prompt; a denial arrives in the
browse callback as `kDNSServiceErr_PolicyDenied`, logged once.

The Bonjour transport runs one thread that owns a single shared daemon connection
and makes every `dns_sd` call:

- **Announce.** The random host has no address record, so the transport
  registers one A record per IPv4 interface on that interface only
  (`DNSServiceRegisterRecord`), then the instance with that host and the network's
  port (`DNSServiceRegister`, no auto-rename). The daemon does not listen on the
  port. Withdrawing deallocates the service and removes the records, which sends
  goodbyes.
- **Browse.** Each instance is resolved on each interface where it appears
  (`DNSServiceResolve`, stopped at the first answer). Its host is then queried for
  IPv4 addresses (`DNSServiceGetAddrInfo`, kept running). The union over
  interfaces is reported. An instance is reported removed when it is gone from
  every interface or has no address left. At most 256 instances are followed,
  the beacon bound of section 5. Instances ignored while full are found again
  by restarting the browse once one leaves.
- **Addresses.** The daemon does not report this device's address changes, so
  the transport compares the IPv4 addresses of running interfaces other than
  loopback and point-to-point every 5 seconds.
- **Failures.** iOS can drop a suspended app's daemon connection, and the daemon
  can restart; a browse or registration can also fail in its callback (access
  denied). Every operation then ends, followed instances are reported removed,
  and the next 5-second tick reads the addresses, reconnects, browses and
  re-registers the current name. A denial granted later in Settings is thus
  picked up without a relaunch.

```mermaid
sequenceDiagram
    participant R as Rust (tape-network)
    participant M as mDNSResponder
    participant P as Peer
    R->>M: RegisterRecord A tape-nonce.local. per interface
    R->>M: Register instance, host tape-nonce.local., listening port
    M-->>P: mDNS announcements and answers
    R->>M: Browse _tape._tcp
    M-->>R: Instance added on interface i
    R->>M: Resolve instance on i
    M-->>R: Host and port
    R->>M: GetAddrInfo IPv4 host on i
    M-->>R: Addresses (added or removed)
    Note over R: Report to discovery state: resolved, removed
```

The Bonjour transport is built on every Apple platform, so macOS tests exercise
it; only iOS selects it by default. macOS desktop keeps `mdns-sd`.

## Alternatives considered

- Rotating secrets on removal: strands offline members. Static credentials fit
  friendly removal and make recognition independent of missed operations.
- Permanent TLS identities: expose a stable identifier before authentication.
- Checking only known keys after secret proof: strands members that missed additions.
- Pairwise secrets: do not cover transitive membership without more exchanges.
- QUIC / iroh / Noise: platform background downloaders require HTTP over TLS;
  a second transport adds complexity without solving a current need.
- Sending the pairing token directly: permits interception and offline guessing.
  SPAKE2 provides password authentication without disclosing the code.
- A separate membership certificate chain: unnecessary under the accepted shared
  credential and friendly-removal model.

## Known limits

- A removed device keeps the secret. Accepted: removal is friendly; hostile
  former members can recognize beacons and can use another key to bypass a
  key-based removal. Devices wipe their library when they learn their removal.
  Delivery of that operation is not guaranteed: refusing a removed key also
  blocks its sync, so even an online removed peer in a two-device library may
  never learn it. It can still receive the operation via an unaware third member.
  A removal-notification protocol is outside this change.
- Anyone possessing the secret can sync unless their signed key is locally
  removed. Members and stored credentials are trusted; operations are not signed.
- A phone serves (sync, pairing, tickets) only while Tape is in the foreground.
  Other devices sync and download from it when it comes back; changes wait,
  nothing is lost.
- `_tape._tcp` reveals that Tape runs on a device. Traffic analysis, MAC addresses and other services are
  outside Tape's identity protection.
- The transport may advertise the old nonce before reporting an address change,
  especially on wake on another network. `mdns-sd` does so until it notices.
  There is no durable TLS identity to probe.
- Discovery requires multicast reachability on the same local network and an
  open shared library. Firewalls, multicast filtering and disconnected networks
  cannot be solved by authentication.
- An active man-in-the-middle can steal a download ticket because platform
  downloaders verify no server certificate. File hashes protect integrity,
  not ticket confidentiality ([0005](0005-downloads.md)).
- No compatibility or migration is provided for the previous protocol.

## Validation

Network tests exercise pairing, downloads, fresh server certificates under every ALPN,
wrong-server privacy, replay/reflection rejection and request revocation.
App tests cover an offline member missing a removal and both restarting on new
ports, a member missing an addition while the inviter is unavailable, and two
members paired independently through offline inviters. Simulations exercise probe
loss, reordered completions, retry fairness, removals, library switches and restarts.
Real-network discovery tests run over `mdns-sd`; on macOS they also run over
Bonjour with a private service type. They cover finding each other, renewal and
withdrawal.
