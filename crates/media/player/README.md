# `tape-player`

Playing music ([ADR 0007](../../../docs/decisions/0007-playback.md)): a
tracklist and a player per platform. Two parts, as for the downloads.

- **`Playback`**, common to every platform. It holds the
  [`tape-tracklist`](../tracklist) `Tracklist`, takes `Command`s, and
  drives the platform's player. It gives the player a short **window**
  (the previous track, the current one, the next two), never the whole
  list. When the player reports a track started by itself, `Playback`
  moves the tracklist there and sets the window again, one item further.
  It publishes a `PlaybackState` on a `watch` channel and the listens and
  problems (`Started`, `Missing`, `Failed`) on a `broadcast` channel.
- **`Player`**, a trait: plays the window, goes from one item to the next
  by itself, reports through `PlayerEvent`s on a channel given when it is
  made. One implementation per platform (later steps).

The app gives `Playback` the files through the `Tracks` trait. A track
with no file on the device is forgotten from the tracklist and reported:
only what is here plays.

## `SimPlayer`

A simulated player, public for the tests of other crates. Virtual time the
test moves with `SimHandle::advance`, no timers. Items last their
`duration_ms` (1 s if unknown); a file named `broken*` fails. The handle
also presses the system's buttons (`press`) and tells what the player was
given (`windows`, `items_given`).

## Tests

`tests/playback.rs`: the window, playing to the end, quick skipping and
"previous", the system's commands, missing and broken files, catching up
after the app was away, repeat, edits ahead, stop and clear, and that only
items from `Tracks` reach the player.
