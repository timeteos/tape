# tape-transfer

Downloading files from other devices, on demand. See
[ADR 0005](../../../docs/decisions/0005-downloads.md).

## Owns

- `Downloads`: the queue. A few files at a time; each one is skipped if
  this device has it, asked of each device in turn, resumed from its
  partial file if a download was cut (even from another device), checked
  (size and BLAKE3 hash; a resumed file that fails is fetched once more
  from the start) and handed to the store. `state()` is a `watch`
  of the current batch: waiting, running, done, failed, bytes, the latest
  failures. `cancel()` drops what is waiting.
- The traits the app implements:
  - `Fetcher`: how bytes get from a peer into a file. **The part that
    differs per platform.** `lan::LanFetcher` (feature `lan`) is the
    desktop one; mobile will bring the system's background downloader.
  - `Store`: whether this device has a file, where to download it, and
    taking it in.
  - `Sources`: the devices to ask.

## Tests

- `tests/downloads.rs`, against fake devices and a folder: a batch
  counted, files already here or queued skipped, devices asked in turn, a
  wrong file never kept, a cut download resumed from another device,
  failures and new batches, no devices, cancelling.

## Does not

- speak HTTP: `tape-network` does (`files.rs`), and `LanFetcher` calls it;
- know the catalog: the app turns an album, a tag or the library into the
  files to fetch (`Catalog::missing_files`);
- download anything on its own: only what it is asked.
