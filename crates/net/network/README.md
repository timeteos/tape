# tape-network

Transport abstraction for every protocol crate (replication, tickets), and the real network: identity, pairing, discovery. See [ADR 0002](../../../docs/decisions/0002-crate-layout.md).

## Owns

- `Network`: the trait protocol crates talk to:
  - `local_peer()`
  - `peers()`: a watch of reachable peers
  - `request(peer, protocol, bytes)`
  - `ping(peer)`
  - `listen(protocol)`: a stream of incoming requests, each with its reply handle
- `Protocol`: a versioned protocol identifier (`tape.replication/3`) that lets
  several protocols share a connection.
- `pairing_code`: the code a user types to pair a device (ADR 0004): a
  private IPv4 address, listening port and a one-time token in 12 Crockford Base32
  characters (`K7Q2-9XMD-3A5B`). Pure functions; `Debug` hides the token.
- `sim`: an in-memory network for tests:
  - links can be cut and healed;
  - requests can be lost, responses lost, and requests duplicated, with
    seeded probabilities so a failing run can be replayed;
  - `SimRng` is the deterministic generator behind it.

With the `lan` feature, the real network ([ADR 0004](../../../docs/decisions/0004-network-and-pairing.md)):

- `identity`: this device's P-256 key pair and self-signed certificate; the
  compressed public key is the `DeviceKey` recorded in libraries, and the
  peer id on the network is the start of its hash, in hex. It is not the
  device id operations carry, which is drawn per library membership
  ([ADR 0001](../../../docs/decisions/0001-operation-log-and-replication.md),
  "Device id").
- `pairing`: the welcome tells the joining device its device id, drawn by
  the inviter, and the inviter's.
- `lan::LanNetwork`: implements `Network` over TLS 1.3 and TCP, with HTTP/2
  inside (`POST /p/<protocol>`). Both sides present their certificate;
  a sync connection is only accepted from, and only made to, a trusted key
  (`Peers`, implemented by the app; `MemoryPeers` for tests). Always binds a free
  port given by the OS (`LanNetwork::local_addr`); `LanConfig` has no port;
  invitations and discovery carry the actual listening port.
- `pairing`: `invite` shows a code, `join` uses it. SPAKE2 on the code,
  bound to the TLS session, then the keys and the library are exchanged.
  3 attempts, 5 minutes, single use.
- `pairing::private_addresses`: the addresses to put in a code.
- `files`: `GET /t/<token>/<blob>` sends a file to a ticket holder as it
  is read ([ADR 0005](../../../docs/decisions/0005-downloads.md), section
  5). It is served on connections *without* a client certificate
  (platform downloaders, HTTP/1.1, one request each, 16 at most at once,
  dropped when they stall), which reach nothing else.
  Whether a token is good is asked of `Tickets` (`tape-transfer`'s desk,
  set with `serve_tickets`, removed with `withdraw_tickets`).
- `discovery::Discovery`: finds members again when their remembered
  addresses are all stale. Announces this device over mDNS (`_tape._tcp`)
  under a name only members recognize (a nonce and an HMAC of the
  library's discovery secret), recognizes the members' announcements,
  remembers their addresses and reports them as found.

## Tests

- `src/pairing_code/tests.rs`: the encoding (ranges, lengths, typing mistakes).
- `src/identity/tests.rs`: keys survive storage, certificates carry them.
- `tests/lan.rs` (feature `lan`, over localhost): trusted requests both
  ways, untrusted devices refused, an impostor at a known address refused,
  callers remembered at their listening port; pairing with the right code,
  wrong codes and the attempt limit, declining, no invitation, nobody
  listening. Expiry is tested in `src/pairing/tests.rs`.
- `tests/anonymous.rs` (feature `lan`): without a client certificate only
  ticket downloads answer, and only a few such connections are served at once.
- `src/discovery/tests.rs`: names recognized only with the right secret and by
  members, a fresh look each time, malformed names ignored; the state
  without the network: a member reported once per new address (not on
  every sync round), announcements seen before the secret or the member
  arrived, rotation, removals.
- `src/pairing/tests.rs`: the invitation state under interleaved exchanges
  (attempts shared by concurrent guesses, one claim, a replaced, cancelled
  or expired invitation).
- `tests/discovery.rs` (feature `lan`, real mDNS on loopback and a private
  port): two members find each other's address.

## Does not

- know what a payload means: protocol crates own their messages and encoding;
- discover devices to pair with: the pairing code carries the address.
  Discovery only finds devices that are already members.
