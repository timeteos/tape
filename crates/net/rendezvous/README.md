# tape-rendezvous

Two devices exchange an invitation in person and receive an isolated
`tape_network::Network` for one operation. See
[ADR 0019](../../../docs/decisions/0019-device-rendezvous.md).

The sender calls `Rendezvous::new(native).invite(operation)`, shows
`invitation.code().display()` and awaits `invitation.accept_with(…)`, which
installs its listeners before the first request is dispatched. Dropping the
invitation withdraws it. The receiver calls `Code::parse`, checks the requested
operation and calls `rendezvous.connect(&code, …)`. Neither chooses a network.

| File | What it does |
|---|---|
| `src/route.rs` | `routes`: the one `match` from two platforms to the transports to try |
| `src/transport/lan/` | The network both devices are on, by mDNS |
| `src/transport/hotspot/` | The temporary access point of an Android device, and the Bluetooth signal that tells an iPhone it is open; NetworkManager on Linux |
| `src/transport/apple_peer/` | Apple peer-to-peer Wi-Fi |
| `src/native.rs` | `NativeLinks`, what Kotlin and Swift do for the last two |
| `src/mobile.rs` | Where they install it (feature `uniffi`) |
| `android/`, `ios/` | The Kotlin, Java and Swift, an Expo module like `tape-player`'s |
| `src/channel.rs` | Listening, dialling and authenticating with the code, for all of them |
| `src/code.rs` | The code, and the names and passphrase derived from it |

To add a transport, add a variant to `Transport`, its module, and its place in
`routes`. The compiler points at the rest.

The code is 12 Crockford Base32 characters shown as `XXXX-XXXX-XXXX`: a fixed
prefix, the sender's platform, the operation, 47 random bits and a check digit.
Never log it or the passphrase. The listener handles up to four concurrent
handshakes, for at most 20 seconds each. The invitation expires after five
minutes, three checked guesses or one successful rendezvous.

Each side gets a session with its own protocol listeners and temporary
peer IDs. Register the operation's handlers on that network. Membership
and permanent identity exchange remain the responsibility of the join
operation. The apps still use their existing library pairing path.

Drop all network clones to close the session. A clean disconnect empties
`peers()`. There is no idle heartbeat yet. A device that loses Wi-Fi without
closing its socket may remain listed until the transport detects the loss.

## Try it on two devices

On the host, then on the guest, which reads the displayed code from stdin:

```sh
cargo run -p tape-rendezvous --example echo -- invite
cargo run -p tape-rendezvous --example echo
```

The example exchanges an echo request and response without opening a library.
