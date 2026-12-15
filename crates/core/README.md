# tape-core

Types shared by the whole workspace. No database, network, UI or audio; the only disk access is hashing a file
to check it against its blob id.

## Contents

- `ops`: the operations a library is made of
  ([ADR 0001](../../docs/decisions/0001-operation-log-and-replication.md)):
  - ids (`DeviceId`, `OpId`, `TrackId`, `TagId`, `BlobId`), `Clock`,
    `Timestamp`, `Version`;
  - `Position`: ordered byte keys for tracks in a tag;
  - `Operation` and its kinds;
  - `TrackArtists`: the artists of a track, up to eight, one replicated field
    ([ADR 0017](../../docs/decisions/0017-track-artists.md));
  - `Author`, the writing side: sequences, hybrid timestamps, `Observed`;
  - `readiness`, `Bases`, `causal_order`, the receiving side;
  - `wire`, the binary encoding.
- String ids at the crate root (`TrackId`, `TagId`, `AlbumId`, `ArtistId`):
  what views and the UI use as opaque keys. Tracks and tags convert from and
  to the typed ids of `ops`. `BlobId` at the root is the one of `ops`.
- Read queries consumed by `tape-catalog`: `TrackFilter`, `TrackQuery`,
  `AlbumGroupQuery`, `TagQuery`, ...; `Album`, `AlbumGroup`, `Artist`.
- [`Elo` and `DuelOutcome`](src/elo.rs) define the shared rating and its
  update. See [track duels](../app/RANKING.md) for the sampling model.
- `import`: what an importer hands the app (ADR 0006).

The lazy play queue (`tracklist`) is not here: it is the `tape-tracklist` crate.

The merge rules themselves are implemented by `tape-catalog` (SQL) and,
as the test reference, by `tape-catalog-model`.
