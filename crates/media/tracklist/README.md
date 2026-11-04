# `tape-tracklist`

The tracklist ([ADR 0007](../../../docs/decisions/0007-playback.md)):
what plays, what played, what comes next. Pure logic: no files, no time,
no randomness of its own.

- A **tape** and a **head**: the track under the head plays; left of it,
  the history (everything the head passed); right of it, the tracks to
  come from the list the user started, in order or shuffled.
- The tracks **added** by the user ("play next", "add to queue"), apart:
  read with `added()`, they play before the rest of the tape and take
  their place on it when they do.
- Only what was played or touched is written out; the rest of the list is
  computed position by position. A shuffle is a Feistel permutation of
  indices, so a list of millions of tracks is shuffled without a copy.
- `upcoming(n)` is exactly what `n` calls to `next()` return: what the
  player is given to prepare.

Which tracks may enter (only those whose file is on the device) is the
caller's business.

## Tests

- `tests/tracklist.rs`: each behaviour.
- `tests/model.rs`: 3,000 random sequences of 60 operations, checked
  after each against a model that writes everything out, and `upcoming`
  against the calls to `next` it announces.
