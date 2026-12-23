# 0019. Device rendezvous for joining a library and sharing files

- Status: Proposed. Track sharing implemented on desktop and mobile, over the LAN or a direct connection. Join still follows [0004](0004-network-and-pairing.md).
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
    pub fn invite(&self, operation: Operation) -> Invitation;
    pub async fn connect(&self, code: &Code) -> Result<Session>;
}

impl Invitation {
    pub fn code(&self) -> &Code;
    pub async fn accept(self) -> Result<Session>;
}

pub struct Session {
    pub operation: Operation,
    pub peer: PeerId,
    pub network: SessionNetwork, // implements tape_network::Network
}
```

`Invitation` owns the pending local attempt. Dropping it cancels the offer.
`Code` is the part the other person receives. The code, QR and NFC adapters
produce or consume this value. The operation identifier is readable before
connecting so the app can explain the action and reject unsupported offers.
Its meaning belongs to the app. A transport may need different connection
details for different pairs of platforms. Those details stay private to the
crate.

The authenticated exchange binds both sides to the same operation. Reject a
mismatch before dispatch. Preserve the existing short-code protections in
[0004](0004-network-and-pairing.md), including expiry, a shared attempt
budget across all representations and consumption on first success. Keep
the 12 characters in three groups of four.

One code serves every transport, so nobody has to know which network the
devices will use. It holds no address: the sender may have none yet, and may
have several. A fixed prefix (`Z`) tells it from a library pairing code. Two
bits give the sender's platform, one the operation, 47 are random and the last
character is a check digit. The check digit and the authenticated exchange
cover all of them. Three wrong guesses end the invitation.

The names that let the devices find each other come from hashes of the code:
the mDNS instance on the LAN, the name and WPA2 passphrase of the temporary
access point, the UUID advertised over Bluetooth. They are visible nearby, so an observer can test guesses against
them offline. The attempt limit alone does not cover that; the 47 random bits
and the five minutes an invitation lasts do. Keep the code private.

People select each other by exchanging the offer. Tape does not advertise
a directory of nearby libraries. A transport can still use platform discovery
to locate the intended device. Scanning a QR code alone cannot make two
isolated devices reachable. If no common transport works, report that failure
before starting the operation. Existing member discovery stays unchanged.

### 3. Tape chooses the network

The receiver knows both platforms once it has read the code. It tries the
transports of this table in order. The sender cannot know who will read its
code, so it gets ready for every receiver of its row at once. When a direct
connection cannot start, it says why and keeps the others. Once the receiver
is connected, it closes those that do not carry the connection.

| Sender ↓ / Receiver → | Android | iPhone, iPad | Linux | macOS, Windows |
|---|---|---|---|---|
| **Android** | LAN, then sender's hotspot | LAN, then sender's hotspot | LAN, then sender's hotspot | LAN |
| **iPhone, iPad** | LAN, then receiver's hotspot ¹ | Apple peer-to-peer | LAN | LAN |
| **Linux** | LAN, then receiver's hotspot | LAN | LAN | LAN |
| **macOS, Windows** | LAN | LAN | LAN | LAN |

¹ iOS does not let Tape see that the hotspot is there: the Android device says
so over Bluetooth. The person sending only confirms in the system's prompt.

| Transport | Finding the device | Link | Port |
|---|---|---|---|
| LAN | mDNS, `_tape-share._tcp` | The network both devices are on | Any |
| Hotspot | Name and passphrase from the code | WPA2 access point opened by Android (Wi-Fi Direct group owner), IPv4 by DHCP | 42871 on the access point |
| Apple peer-to-peer | Bonjour, `_tape-share._tcp` | AWDL, or the LAN: the system picks | 42871 on loopback, relayed by Swift |

All of them carry the same thing over TCP: the TLS channel authenticated by
the code, then `SessionNetwork`.

The first table is one `match`, `routes` in
[`route.rs`](../../crates/net/rendezvous/src/route.rs). Each transport is a
module of [`transport/`](../../crates/net/rendezvous/src/transport) that knows
nothing of the others. What only Kotlin or Swift can do goes through one trait,
`NativeLinks`, implemented in the crate's `android/` and `ios/` folders. Each
attempt has its own id: closing an old one leaves a newer one alone, even for
the same code.

- **LAN first.** It keeps internet access and asks nothing. The receiver looks
  for 5 seconds before leaving its network, or 20 when it has no other way. A
  network that blocks mDNS or isolates its clients looks like none in common,
  and the direct connection takes over.
- **Hotspot.** The Android device creates a nonpersistent Wi-Fi Direct group,
  which accepts ordinary Wi-Fi clients. A local-only hotspot did not honor the
  requested credentials on the test Galaxy S9. It asks for the 5 GHz band, then
  for any band if Android refuses or opens nothing within 8 seconds: left to
  itself, the S9 picked 2.4 GHz, where the radio took 85 of the 89 seconds of a
  330 MB share. It requires Android 10, and
  permission for nearby devices (location before Android 13). Without them only
  the LAN remains. A Linux guest waits until it sees the access point, then
  uses an in-memory NetworkManager profile with no default route or DNS. On
  release it deletes the profile and requests the previous connection again,
  unless the user already switched.
- **Bluetooth signal.** An iPhone cannot know who will read its code, nor see
  the access point that the receiver opens. While it shows the code, it
  advertises a UUID derived from it. Once its access point is open, the Android
  device finds that UUID, connects and reads one empty value. The read is the
  signal: the iPhone joins. There is no pairing, and nothing secret goes over
  Bluetooth. Someone nearby could give the signal early, which only makes this
  share fail. The iPhone advertises because not every Android device can: the
  test Galaxy S9 reports success while its Bluetooth chip refuses every
  advertisement. If Bluetooth is refused, or off on the iPhone, this pair needs
  a common network and the apps say what to turn on. The Android app reads the
  sender's platform in the code and asks to turn Bluetooth on before it
  connects, as it asks for Wi-Fi before any share. iOS asks for the permission the
  first time a code is shown, whoever receives. A button on the iPhone needed
  no Bluetooth, but asked the user to know which device was on the other side
  and when its network was ready.
- **LAN only.** Neither an iPhone nor a laptop running Linux opens an access
  point that the other can join. Tape cannot change the Wi-Fi network of a Mac
  or a Windows computer yet.

### 4. Return a network ready for use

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

**Share tracks.** The host displays the same 12 characters as a QR code and in
three groups for typing. The recipient can scan on mobile or type the code on
either platform. The code appears at once: nothing is exported before the
recipient accepts.

Before preview, compare the two library IDs over the authenticated session
(`tape.sharing.library/0`). The guest sends a digest scoped to its temporary
session identity. Equal IDs end the exchange with “Same library” on both
devices, even if a member lacks the audio. No audio is sent or imported.
Names can coincide across independent libraries. This check grants no rights.

For different libraries, the sharing protocol (`tape.sharing/0`) shows
the sender's device name, the title and cover of the selection, its number of
tracks and total bytes. The cover is a file the sender already has, sent as
it is: its largest thumbnail, or the original of a smaller cover. The recipient
decodes it once, within limits, before showing it. The total is that of the stored files, close to the size of the copies sent.
Declining closes the session.

After acceptance both devices work on one track at a time, so that neither
needs the space for a second copy of a large tag. The recipient asks for an
item. The sender makes the [exported](0006-importing-files.md) copy of the
track, with its embedded metadata, when its turn comes, and prepares the next
one meanwhile. The recipient pulls it in blocks of up to 1 MiB into a fresh
temporary directory, under a numeric name of its own, so the peer controls no
path. It hands the file to the import queue, which deletes it once imported,
and asks for the next one when no other file waits there. The share takes
its turn in the queue after the imports already asked for.

A tag comes last: its name, its description and its picture. It applies to the
tracks received, in the order they came. A track that cannot be exported or
imported is skipped, and the devices say how many were. The recipient refuses
what was not announced: more tracks, or more bytes than the total and a margin
for the metadata.

If the connection is lost, the tracks already received stay in the library,
without the tag. Sharing again completes it: a track whose audio is already in
the library is not duplicated, but its file is sent again.

Neither side exchanges library secrets or registers replication, remote
control or library download handlers.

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

- NFC and migrating library admission remain open. Joining a temporary network
  can interrupt internet connectivity on devices with one Wi-Fi interface. The
  apps say so while it happens.
- `Network` limits each request and response to 32 MiB. Ordinary
  [background downloads](0005-downloads.md) still use HTTPS URLs.
  Keep both apps open during a share: nothing continues in the background.
  The sender needs temporary space for two tracks, the recipient for the music
  itself and two tracks more.
- Verify that an offer used through one modality cannot be reused through
  another, a changed operation fails, and a share cannot reach library
  listeners. Exercise join and first sync with LAN discovery disabled and
  no reusable peer address. Verify cancellation and release of the native
  connection on both devices.
