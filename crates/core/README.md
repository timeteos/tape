# tape-core

Types shared by the whole workspace. Pure: no disk, network, UI or audio.

## Contents

- `ops`: the operations a library is made of
  ([ADR 0001](../../docs/decisions/0001-operation-log-and-replication.md)):
  - ids (`DeviceId`, `OpId`, `TrackId`, `TagId`, `BlobId`), `Clock`,
    `Timestamp`, `Version`;
  - `Operation` and its kinds;
  - `Author`, the writing side: sequences, hybrid timestamps, `Observed`;
  - `readiness`, `Bases`, `causal_order`, the receiving side;
  - `wire`, the binary encoding.
- String ids at the crate root (`TrackId`, `TagId`, `BlobId`, `AlbumId`,
  `ArtistId`): what views and the UI use as opaque keys. Tracks, tags and
  blobs convert from and to the typed ids of `ops`.
- Read queries consumed by `tape-catalog`: `TrackFilter`, `TrackQuery`,
  `AlbumGroupQuery`, `TagQuery`, ...; `Album`, `AlbumGroup`, `Artist`.
- `tracklist`: the lazy play queue; shuffle uses a Feistel permutation.

The merge rules themselves are implemented by `tape-catalog` (SQL) and,
as the test reference, by `tape-catalog-model`.
