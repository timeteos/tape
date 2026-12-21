# 0019. Device rendezvous for joining a library and sharing files

- Status: Proposed, not implemented
- Date: 2026-12-21

## Context

Two people in the same room want to pass an album from one Tape library to
another. One selects the album and shows a code. The other scans it, sees
what is on offer and accepts. The same gesture can add a phone to a library,
with very different consequences for what the phone can access afterwards.

Today [pairing](0004-network-and-pairing.md) combines a typed code, a LAN
connection and library admission. The code contains a private IPv4 address,
a port, a one-time token and a check digit. After admission the app remembers
the inviter's address and starts replication separately. With a direct
wireless connection there may be no address the app can reuse, and releasing
the connection after admission may leave the new member with an empty
catalog.

Tape already has an interface for exchanging messages with authenticated
peers. Replication uses [`Network`](../../crates/net/network/src/lib.rs)
to send requests and listen for them without knowing how bytes travel.

## Decision

### 1. Keep three choices independent

| Choice | Examples | Owner |
|---|---|---|
| How people exchange an invitation | Type a code, scan a QR code, tap phones over NFC | `tape-rendezvous` and its platform adapters |
| How devices carry messages | Existing LAN, direct wireless connection | Transport implementations behind `tape-rendezvous` |
| What the devices do together | Join a library, share selected files | `tape-app` and the operation's protocol |

Add `crates/net/rendezvous`. **`tape-rendezvous` depends on `tape-network`**
and gives the app an authenticated instance of its existing `Network` trait.
The app uses the same operation code whether the invitation was typed or
scanned and whether the devices share a LAN or establish a direct connection.
Both operations can use any available transport.

This revises the ownership of pairing in [0002](0002-crate-layout.md) and
[0004](0004-network-and-pairing.md). Keep the network contract, shared
transport primitives, LAN member network and simulator in `tape-network`.
Move invitation handling out of the library-specific pairing path. Keep
platform negotiation and any Kotlin or Swift adapters with `tape-rendezvous`.
Library admission belongs to the join operation. Replace the old join path
when moving it over.

### 2. One invitation, one operation, one peer

The public API has the following shape. Names and signatures are illustrative.

```rust
impl Rendezvous {
    pub async fn invite(&self, operation: Operation) -> Result<Invitation>;
    pub async fn connect(&self, offer: Offer) -> Result<Session>;
}

impl Invitation {
    pub fn offer(&self) -> &Offer;
    pub async fn accept(self) -> Result<Session>;
}

pub struct Session {
    pub operation: Operation,
    pub peer: PeerId,
    pub network: SessionNetwork, // implements tape_network::Network
}
```

`Invitation` owns the pending local attempt. Dropping it cancels the offer.
`Offer` is the part the other person receives. The code, QR and NFC adapters
produce or consume this value. The operation identifier is readable before
connecting so the app can explain the action and reject unsupported offers.
Its meaning belongs to the app. A transport may need different connection
details for different pairs of platforms. Those details stay private to the
crate.

The authenticated exchange binds both sides to the same operation. Reject a
mismatch before dispatch. Preserve the existing short-code protections in
[0004](0004-network-and-pairing.md), including expiry, a shared attempt
budget across all representations and consumption on first success. The
current 12 characters already use all 60 bits. The new encoding must account
for the operation without reducing the token or losing typo detection.

People select each other by exchanging the offer. Tape does not advertise
a directory of nearby libraries. A transport can still use platform discovery
to locate the intended device. Scanning a QR code alone cannot make two
isolated devices reachable. If no common transport works, report that failure
before starting the operation. Existing member discovery stays unchanged.

### 3. Return a network ready for use

Both sides receive a separate `SessionNetwork` with exactly one remote peer.
They can immediately use `request(peer, protocol, bytes)` and
`listen(protocol)`. The network owns the resources that keep the connection
alive, including any native session. Dropping the invitation after connection
cannot tear down the network.

Authentication establishes that the peer participated in this rendezvous.
Library membership requires a separate decision. Each session has its own
protocol listeners, isolated from the open library's `LanNetwork`. Register
only the handlers for the agreed operation and its current phase. Requests
for other protocols get `NoHandler`. Never insert a visitor into the open
library's peer set merely because the rendezvous succeeded.

**Join a library.** Run the identity exchange and admission from
[0004](0004-network-and-pairing.md) over the session. Preserve the ordering
of membership writes and the welcome. Once admission succeeds, use the
verified device identities for replication and keep the session network
alive on both devices through the first sync. Subsequent LAN sync uses
ordinary member discovery. A disconnect after admission leaves a member
that can resume sync when a member becomes reachable again.

**Share files.** Once the session is established, the sharing protocol sends
a summary of the selected export. The recipient sees a prompt such as
“Receive 12 tracks (342 MB) from Alice?” Declining closes the session.
Only after acceptance does the sender transfer the files and their relative
paths. Both devices use
the existing [import and export rules](0006-importing-files.md). The
recipient owns an independent copy. Neither side exchanges library secrets
or registers replication, remote control or library download handlers.
Close the session when the transfer ends.

## Alternatives considered

- **Return a raw stream to the app.** Each operation would have to provide
  framing, request routing and replies already available through `Network`.
- **Attach visitors to the open library network.** Every existing and future
  listener would have to distinguish visitors from members.
- **Exchange catalog records for sharing.** This adds a second interchange
  format alongside the audio tags and playlists Tape already maintains.
  File export and import cost extra I/O and only preserve what those formats
  represent.

## Consequences

- Start with typed invitations on the LAN and exercise both operations with
  the same network contract. QR and NFC support can follow independently.
  The direct transport, supported platform pairs and exact offer encodings
  remain open. No particular mobile API is assumed to work across platforms.
- `Network` limits each request and response to 32 MiB. Share large files in
  bounded chunks. Ordinary [background downloads](0005-downloads.md) still
  use HTTPS URLs. A working direct session for replication does not by itself
  enable those downloads. Mobile sharing also needs import/export support.
- Verify that an offer used through one modality cannot be reused through
  another, a changed operation fails, and a share cannot reach library
  listeners. Exercise join and first sync with LAN discovery disabled and
  no reusable peer address. Verify cancellation and release of the native
  connection on both devices.
