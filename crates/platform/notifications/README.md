# Local notifications

An injectable, asynchronous API for local OS notifications. No push server,
catalog access or app policy lives here. `Notifications` exposes permission
status, an explicit permission request, `show` and `dismiss`. Reusing a string
ID replaces the previous notification. Delivery means the OS accepted the
request, not that the user saw a banner (Focus settings can suppress it).

The default build has no native dependencies. Enable `native` and call
`platform(app_id)` to use the current backend:

- macOS/iOS: UserNotifications, via `mac-usernotifications`; real permission
  status and explicit authorization. Requires a correctly bundled application
  with its own bundle ID (and signing for macOS). On macOS, a replaced banner is
  animated away before the new one shows, and removing a notification whose
  banner is on screen takes the next banner down with it: a reused ID posts
  under a new system ID, and the notifications it replaces are removed once
  their banners have expired (iOS shares the scheme).
- Linux: the desktop D-Bus notification service, with a persistent connection
  and the installed desktop entry as the application identity. Titles are plain
  text and body markup is escaped. Reusing an ID closes the previous
  notification and posts a new one (`replaces_id = 0`) instead of replacing in
  place, avoiding a GNOME Shell `MessageTray` crash when a replacement arrives
  while the previous banner is hiding. Ephemeral notices (`transient`) set the
  FreeDesktop `transient` hint so they do not stay in the notification panel
  once their banner hides. There is no runtime authorization prompt, but the
  desktop environment may suppress delivery.
- Windows: WinRT toast notifications. Registers the supplied AppUserModelID
  for the current user and uses stable tags/groups to replace and remove
  notifications. Windows 10 may
  have no notification settings for the sender until its first toast. Windows
  controls banner visibility, and Tape does not request runtime authorization.
- Android: the Expo bridge installs `TapeNotificationHost` via the `uniffi`
  feature. It declares POST_NOTIFICATIONS, requests runtime permission on Android
  13+, uses a dedicated channel and stable string tags, and launches Tape on tap.
  Native permission callbacks resolve by request ID without blocking UI or Rust
  command processing. Artwork is sampled to a bounded thumbnail before decoding.
- Other targets: explicit `Unsupported`. No desktop dependencies are compiled
  for Android.

`Unavailable` is the default application service, used by tests and hosts which
have not configured notifications. It never displays anything or prompts for
permission. Notification delivery never requests permission implicitly.

The desktop and mobile app assemblies inject their native service. On iOS the
Rust Apple backend uses the host app's bundle identity; CocoaPods links the
UserNotifications framework. Artwork attachments always use a disposable copy,
so the OS may move the attachment without consuming library artwork. Actions,
scheduling, media-session controls and Live Activities are outside this scope.

## App policy

`tape-app` owns wording, category preferences, deduplication and grouping:

- Download errors are enabled by default, subject to OS permission. Both command
  failures (including networking disabled) and final transfer failures notify.
  A running batch updates at most once per five seconds and is summarized at
  completion. Retries inside the transfer engine and cancellation aren't errors.
  Only audio files notify: a cover that fails is listed in the downloads view,
  never notified.
- Track changes are opt-in in desktop Settings or the mobile Settings tab. A notification contains title,
  artist and local artwork. On desktop, track changes notify only while Tape’s
  window is inactive. Position updates and pause/resume do not notify.
- Each category has one replaceable pending slot and a stable OS ID. Disabling a
  category discards its pending notice and queues dismissal in delivery order.
- Session-owned tasks handle delivery, with a five-second delivery timeout.
  OS errors are logged; they never fail playback/downloads or generate another
  notification. Preferences are stored locally per device, outside replication.

Desktop Settings and the mobile Settings tab expose both preferences and
an explicit permission button. Preference changes patch one field on the serial
command queue, so rapid toggles cannot overwrite another category. They require an open library, like the app command
channel. Permission requests/status queries are session-owned background tasks;
a pending dialog never blocks playback commands. Repeated requests are guarded.

## macOS development

`cargo run` is unbundled and cannot use UserNotifications under Tape's identity.
Build the local development bundle instead:

```sh
apps/desktop/scripts/bundle-macos.sh
open target/desktop/Tape.app
```

Open a library, go to Settings, allow notifications, then enable Track changes
if desired. The script builds a debug app with `com.tape.desktop`, copies its
UI assets, and signs it ad hoc. It does not launch it or change OS permissions.

## Checks

```sh
cargo test -p tape-app -p tape-notifications -p tape-mobile -p tape --features tape-mobile/uniffi
cargo check -p tape-notifications --features native --target aarch64-apple-darwin
cargo check -p tape-notifications --features native --target aarch64-apple-ios
cargo check -p tape-notifications --features native --target aarch64-apple-ios-sim
cargo check -p tape-notifications --features native --target x86_64-unknown-linux-gnu
cargo check -p tape-notifications --features native --target x86_64-pc-windows-gnu
cargo check -p tape-notifications --features native,uniffi --target aarch64-linux-android
```

Unit and app integration tests use a recording service; they do not post real
notifications, request OS permission or require a notification daemon.
