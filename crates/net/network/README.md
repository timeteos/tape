# tape-network

Transport abstraction for every protocol crate (replication, and later
discovery and transfer). See [ADR 0002](../../../docs/decisions/0002-crate-layout.md).

## Owns

- `Network`: the trait protocol crates talk to:
  - `local_peer()`
  - `peers()`: a watch of reachable peers
  - `request(peer, protocol, bytes)`
  - `ping(peer)`
  - `listen(protocol)`: a stream of incoming requests, each with its reply handle
- `Protocol`: a versioned protocol identifier (`tape.replication/1`) that lets
  several protocols share a connection.
- `pairing_code`: the code a user types to pair a device (ADR 0004): a
  private IPv4 address and a one-time token in 8 to 12 Crockford Base32
  characters (`K7Q2-9XMD`). Pure functions; `Debug` hides the token.
- `sim`: an in-memory network for tests:
  - links can be cut and healed;
  - requests can be lost, responses lost, and requests duplicated, with
    seeded probabilities so a failing run can be replayed;
  - `SimRng` is the deterministic generator behind it.

With the `lan` feature, the real network ([ADR 0004](../../../docs/decisions/0004-network-and-pairing.md)):

- `identity`: this device's P-256 key pair and self-signed certificate; the
  compressed public key is the `DeviceKey` recorded in libraries, its hash
  the device id, and the peer id on the network is that id in hex.
- `lan::LanNetwork`: implements `Network` over TLS 1.3 and TCP, with HTTP/2
  inside (`POST /p/<protocol>`). Both sides present their certificate;
  a sync connection is only accepted from, and only made to, a trusted key
  (`Peers`, implemented by the app; `MemoryPeers` for tests). Listens on
  `DEFAULT_PORT` (47474).
- `pairing`: `invite` shows a code, `join` uses it. SPAKE2 on the code,
  bound to the TLS session, then the keys and the library are exchanged.
  3 attempts, 5 minutes, single use.
- `pairing::private_addresses`: the addresses to put in a code.

## Tests

- `src/pairing_code.rs`: the encoding (ranges, lengths, typing mistakes).
- `src/identity.rs`: keys survive storage, certificates carry them.
- `tests/lan.rs` (feature `lan`, over localhost): trusted requests both
  ways, untrusted devices refused, an impostor at a known address refused,
  callers remembered at their listening port; pairing with the right code,
  wrong codes and the attempt limit, declining, no invitation, nobody
  listening. Expiry is tested in `src/pairing.rs`.

## Does not

- know what a payload means: protocol crates own their messages and encoding;
- discover devices: the pairing code carries the address, then devices
  remember each other's addresses.
