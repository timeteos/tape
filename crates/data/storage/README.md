# tape-storage

Which files this device has: the `storage` table of the device database,
shared by all the libraries of the device. See
[ADR 0003](../../../docs/decisions/0003-device-storage.md) and
[ADR 0005](../../../docs/decisions/0005-downloads.md), section 3.

## Owns

- One row per blob: `path`, `status` (`present`, `downloading`,
  `missing`), `origin` (`user`: imported in place, never deleted by the
  app; `app`: in the app's folders), `size`.
- `locate(blob)`: where the file is if it is here, keeping the row true:
  a present file gone becomes `missing`; a missing file found again is
  hashed and becomes `present` if unchanged.
- `is_file_of(path, blob, size)`: the size, then the BLAKE3 hash.

## Does not

- decide what to download or delete: the app does;
- know libraries: which library uses a file is asked of the libraries.
