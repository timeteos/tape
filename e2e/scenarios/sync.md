# Two-device sync scenarios

These scenarios extend the existing two-device suite (`onboarding`, `slow-sync`, `concurrent`, `metadata-sync`, `downloads`) using shared steps from `steps.yml` and synthetic fixtures from `e2e/fixtures.sh`.

Validate all of them from `e2e/` with:

```sh
uv run --locked e2e --check scenarios/sync-*.yaml
```

| Scenario | Fixtures | Network | What to verify |
| --- | --- | --- | --- |
| [sync-tag-header-edits](sync-tag-header-edits.yaml) | `simple_track` | `partition` → `normal` | Merge concurrent offline tag rename and description edit, then propagate clearing the description |
| [sync-tag-delete-race](sync-tag-delete-race.yaml) | `simple_track` | `partition` → `normal` | Confirm tag deletion on A wins over concurrent offline track tagging on B while keeping tracks |
| [sync-tag-name-collision](sync-tag-name-collision.yaml) | `simple_track` | `partition` → `normal` | Disambiguate offline same-named tags with ` - 1` on both peers and clear the suffix after rename |
| [sync-track-delete-race](sync-track-delete-race.yaml) | `simple_track` | `partition` → `normal` | Confirm library track deletion on A wins over concurrent offline title edit on B and cleans up tag membership |
| [sync-editor-conflict-reload](sync-editor-conflict-reload.yaml) | `simple_track` | `normal` | Trigger live metadata editor conflict detection, reload the conflicting field while keeping non-conflicting edits, and save again |
| [sync-artist-rename-propagation](sync-artist-rename-propagation.yaml) | `simple_track` | `normal` | Propagate adding a second artist on A and library-wide artist rename on B back to Artists, Search and metadata on A |
| [sync-album-regroup-propagation](sync-album-regroup-propagation.yaml) | `volumes` | `normal` | Batch-edit an 8-track album's title and year on A and verify regrouping in Albums and Artists on B |
| [sync-bidirectional-import](sync-bidirectional-import.yaml) | `simple_track`, `credits`, `volumes` | `partition` → `normal` | Merge disjoint offline imports from both devices to 29 tracks and transfer album audio in both directions |
| [sync-catalog-slow-link](sync-catalog-slow-link.yaml) | `catalog` | `slow` → `normal` | Sync an 80-track catalog and download an album over a slow link, then propagate a metadata edit back to A |
| [sync-auto-download-tag](sync-auto-download-tag.yaml) | `simple_track` | `normal` | Enable tag-based automatic downloads on B, verify `auto_kept` removal protection, and auto-fetch a newly tagged track from A |
| [sync-auto-download-library](sync-auto-download-library.yaml) | `simple_track`, `credits` | `partition` → `normal` | Enable Keep the whole library on B, auto-fetch tracks imported on A after reconnect, and keep local files when turned off |
| [sync-last-copy-and-redownload](sync-last-copy-and-redownload.yaml) | `simple_track` | `normal` | Verify last-copy removal warning on A clears after B downloads the track, remove A's copy, and re-download it from B |
| [sync-download-failure-retry](sync-download-failure-retry.yaml) | `simple_track` | `partition` → `normal` | Observe download failure indicator during partition, then recover via `Retry` in the Downloads popover after reconnect |
| [sync-care-credits-propagation](sync-care-credits-propagation.yaml) | `credits` | `normal` | Apply Library care guest-credit fix from remote-only peer B, preserve `Wanderer / Exit`, and verify sync and clean rescan on A |
| [sync-care-duplicate-imports](sync-care-duplicate-imports.yaml) | `simple_track` | `partition` → `normal` | Import the same folder offline on both peers, inspect `Same file` duplicates in Library care Compare, and sync deduplication |
| [sync-leave-and-rejoin](sync-leave-and-rejoin.yaml) | `simple_track` | `normal` | Leave Probe Library from B via armed confirmation, verify removal and new tag on A, then rejoin B with a fresh invitation |
