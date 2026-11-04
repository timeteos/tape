# tape-downloader

The platform's downloader: the one part of downloading that differs per
platform, behind one trait. See [ADR 0005](../../../docs/decisions/0005-downloads.md),
section 2.

## Owns

- `Downloader`: `submit(jobs)` (a ticket URL, a destination, a size),
  `cancel`, `active`, and optionally `progress`. Every job ends with exactly
  one `Event` (`Finished` or `Failed`), sent to the channel given when the
  downloader is made, even when cancelled (before `cancel` returns) or when
  it ended while the app was not running (at the next start).
- `desktop::DesktopDownloader`: an HTTPS client (HTTP/1.1, TLS 1.3, any
  server certificate: the file is checked by its hash afterwards), three
  files at a time, run by the app and gone with it. It stops a file larger
  than expected and deletes what a failed or cancelled job wrote.
- `platform()`: the downloader of the platform it is compiled for. Until the
  Android (WorkManager) and iOS (background `URLSession`) ones exist, the
  desktop one everywhere.

## Tests

- `tests/desktop.rs`, against the real ticket route of `tape-network` on
  localhost: a download, a bad ticket, a file larger than expected, an
  unreachable device, a cancelled job (one event, no file), and a ticket
  connection that reaches nothing but `/t/`.

## Does not

- check files, choose devices or retry: `tape-transfer` does.
