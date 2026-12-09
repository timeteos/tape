# tape-storage

Which files this device has: the `storage` table of the device database,
shared by all the libraries of the device. See
[ADR 0003](../../../docs/decisions/0003-device-storage.md) and
[ADR 0005](../../../docs/decisions/0005-downloads.md), section 3.

## Owns

- One row per blob: `path` (always in the app's folders), `status`
  (`present`, `downloading`, `missing`), `size`, and for an image its
  pixel `width` and `height`, set when the download finishes.
- `claim` (a download) and `claim_for_import` (an import, which may also
  take a `missing` row back: ADR 0006); `forget_missing`, for a track the
  user downloads again (ADR 0005, section 3).
- `imported_sources`: the files imported on this device, with their size
  and modification time, so that importing a folder again skips those
  unchanged.
- `locate(blob)`: where the file is if it is here, keeping the row true:
  a present file gone becomes `missing`; a missing file found again is
  hashed and becomes `present` if unchanged.
- `is_file_of(path, blob, size)`: the size, then the BLAKE3 hash.

## Does not

- decide what to download or delete: the app does;
- know libraries: which library uses a file is asked of the libraries.
