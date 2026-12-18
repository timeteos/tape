# 0013. Device settings

- Status: Proposed; implemented on desktop (settings modal); mobile edits only
  its notification preferences and its automatic downloads (whole library, tags and margin)
- Date: 2026-11-18

## Context

Some choices belong to one device, not to a library:

- how the app looks: theme, row density, text size, which track columns
  show, which side the rail is on;
- which notifications it sends;
- the last All Music grouping and the sort for each sortable view;
- whether it keeps the whole library or selected tags on its disk, and how much free space those
  downloads must leave ([0005](0005-downloads.md), "Automatic downloads").

A library is replicated ([0001](0001-operation-log-and-replication.md)); these
choices are not. A laptop and a phone sharing a library want different
columns, text sizes and downloads. Some of the choices exist before any library
does: the setup screen has a theme too.

The question: where do these choices live, how is their format checked, and how
does an edit reach the disk and the UI without two edits overwriting each
other?

## Decision

### One value per device

All of them are one value, `DeviceSettings` (`crates/app/src/settings.rs`).
It is stored as JSON in the device database
([0003](0003-device-storage.md)), in `config_store_meta` under the key
`device_settings`. It is never replicated.

| Field | Holds |
|---|---|
| `theme` | `System` (follows the OS), `Dark`, `Light` |
| `row_density`, `text_size` | track row height and text scale |
| `columns` | which optional track columns show |
| `rail_side` | left or right |
| `sidebar_width` | the desktop sidebar's width in pixels, which the desktop bounds |
| `volume_normalization` | play loud albums quieter ([0007](0007-playback.md), "Volume normalization"; on) |
| `notifications` | download errors, track changes |
| `telemetry` | send the startup ping (`crates/app/src/telemetry.rs`; on) |
| `auto_download_margin_bytes` | free space automatic downloads leave (5 GB) |
| `all_music_group_by` | the last All Music grouping |
| `all_music_track_sort`, `all_music_album_sort` | the sorts used by the two sortable All Music views |
| `tag_sorts` | the track sort for each tag selection |
| `auto_downloads` | per `LibraryId`, what this device keeps: `AutoDownload::All` or `AutoDownload::Tags` (never empty); no entry keeps nothing |

A device is one person's: these settings say how that person likes to see and
keep their music, whichever library they open. They are not per library. The
All Music grouping and sorts are shared by all libraries on the device.
Each library opens in the last All Music grouping. A tag view always lists
tracks and remembers its sort by the selected tag IDs. Automatic download choices for tracks are
kept per library, keyed by library id. The free-space margin applies across libraries.

### Format and version

The stored text is an envelope:

```json
{"version": 0, "settings": { "theme": "System", "...": "..." }}
```

- `SETTINGS_VERSION` names the format. Any change to the fields or their
  serialized form bumps it.
- On reading: no value is the default settings. A different version, or text
  that does not parse, is the default settings and a warning in the log.
  There is no migration: a version change resets this device's preferences
  once.
- No field has a serde default, so a value written by another format never
  half-parses into a mix of stored and default fields.
- A test pins the exact JSON of the default settings. Changing a field without
  changing that string fails it, and the string sits next to the rule to bump
  the version.
- Sorts are the exception. Their keys are `tape_core` types, outside this
  file and outside the pinned string. A stored sort that does not parse, repeats
  a key, or orders by tag order descending reads as no sort: the listing takes
  its default, and the rest of the settings are kept.

### Edits

Every edit goes through `Device` as a closure that edits the current value.
Settings commands carry a `DeviceSettingsChange` (such as `SetTheme`,
`SetTrackColumn` or `SetNowPlayingNotifications`), which the controller applies via `Device::update_settings`.
Internal callers use `Device::update_settings` when they wait for durability
(automatic downloads, leaving a library), and `Device::edit_settings` for
high-frequency navigation preferences (All Music grouping and listing sorts) so
view switches and sorts update `CatalogState` immediately without blocking on a
disk fsync.

- `Device::update_settings`:
  1. takes `Device::settings_write`, so disk writes run one at a time;
  2. applies the edit to a clone of `device.settings` and writes the whole value
     to the device database (a failed write leaves `device.settings` untouched);
  3. applies the edit to `device.settings` and returns `(before, after)`.
- `Device::edit_settings`:
  1. optimistically updates `device.settings` in memory and spawns a background
     write under `settings_write` (saving the latest `device.settings`);
  2. on shutdown, any in-flight optimistic write is awaited alongside playback
     shutdown.

An edit names one field rather than carrying a whole value. Two quick clicks
(two columns hidden in a row, a sort changed while a tag is ticked) then
cannot overwrite each other with a stale copy.

```mermaid
sequenceDiagram
    participant UI as Desktop / mobile
    participant C as Controller or files worker
    participant D as Device::update_settings
    participant DB as device database
    participant N as device.settings node
    UI->>C: a command (settings, sort, listing, tag)
    C->>D: closure editing DeviceSettings
    D->>D: lock settings_write, apply to current
    D->>DB: write JSON envelope
    D->>N: publish
    N-->>UI: new DeviceSettings (watch)
```

Who sends edits:

- the Settings modal: `AppCommand::UpdateDeviceSettings`, or
  `SetupCommand::UpdateDeviceSettings` on the setup screen;
- the catalog: changing the All Music grouping or a view’s sort remembers it
  (`catalog/mod.rs`);
- the files worker: `FileCommand::SetAutoDownloadTag` and `FileCommand::SetAutoDownloadLibrary`
  (`files/auto_download.rs`);
- leaving a library: `DeviceSettings::forget_library` drops its automatic download choices.

The automatic downloads also hold their own lock
(`AutomaticDownloads::preferences`) around download preference edits and around each
run. Each run queues files using the current preferences. That lock is
taken before `settings_write`, never the other way around. A run does not hold
`settings_write` while it reads the catalog, so sorting a list never waits for
it. Once leaving forgets the library, the lock's flag is set and pending edits
to that library's download choices are dropped.

### Reading

The same runtime node is in `SetupView` and `AppView`: one value from the setup
screen to any library, read at `Device::open`. Readers in `tape-app` read the
node, not the database: the catalog for a selection's listing, the automatic
downloads for their library choices and margin, the notifications for their preferences.

On desktop, the root view keeps the last settings and renders from them:

- **Theme.** Two palettes in `theme.rs`. Each render picks one from the setting
  and the window's appearance, and a change of the OS appearance re-renders.
  `System` follows it live.
- **Text size.** Scales the window's rem size (0.9, 1, 1.15). Everything
  sized in rems follows it: text, gaps, some padding. The track row height is
  36 (comfortable) or 28 (compact) pixels times the same scale.
- **Columns and rail side.** Read by the track list header and rows, and by the
  rail of each listing.

The Settings modal (gear button, Ctrl/Cmd+, the macOS app menu) edits every display and notification preference,
in pages grouped by what they apply to: the open library (Devices & sync,
Storage, and the Listening stats and Ranking duels, which edit no setting), this computer (Appearance, Browsing, Playback, Notifications) and
About. The catalog edits grouping and sort preferences as the person browses.
The Storage page shows the open library's Whole library switch and lists tags
when the switch is off, with the free space to leave and the files folder. Removing downloaded files keeps the audio of tracks
chosen for automatic download ([0005](0005-downloads.md), "Automatic downloads").

## Alternatives considered

- **A table per kind of setting** (one for listing views, one for automatic
  download choices, keys in `config_store_meta` for the rest). Each new setting
  then needs a schema change, its own store code and its own text encoding, and
  nothing checks their formats together.
- **Replicated settings**, stored in the library. Columns, text size and the
  disk's downloads depend on the device. A setting meant for one library
  across devices would be a library feature, replicated as an operation.
- **Migrating old formats.** Against the project's policy: settings are cheap
  to choose again, and a reset is one log line.
- **Serde defaults for new fields.** A format change would then load silently,
  with the new fields at their default and nothing saying the version is wrong.
- **Sending the whole new value from the UI.** Simpler commands, but two edits
  in flight would each write a copy that misses the other.

## Consequences

- Adding a setting: one field, its default, one `DeviceSettingsChange`
  variant, a new pinned string and a bumped `SETTINGS_VERSION`. Every
  device then starts again from the default settings.
- Every edit rewrites the whole value. It is small, but `tag_sorts` gains an
  entry for each tag selection explicitly sorted and is never pruned. Deleting a tag
  leaves its selections behind; they match nothing and cost a few bytes each.
- Leaving a library drops its automatic download choices and keeps its saved sorts.
- Every edit publishes the whole value. On desktop, a sort change re-renders
  the root view once more; on mobile, it re-sends the notification preferences.
- Mobile uses the shared catalog grouping and sort preferences. Its settings UI
  edits notification preferences and automatic download choices.
