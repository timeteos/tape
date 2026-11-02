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

## Does not

- know what a payload means: protocol crates own their messages and encoding;
- open sockets yet. The real LAN implementation (with authentication of
  paired devices) is still to be written.
