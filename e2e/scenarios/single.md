# Single-device desktop workflows

Each case starts with a fresh Probe Library on device A. The fixture column names
the synthetic folder imported from Tape fixtures.

| Scenario | Fixture | Check |
| --- | --- | --- |
| [settings-columns](settings-columns.yaml) | simple_track | Hide and restore album metadata in Tracks. |
| [settings-density](settings-density.yaml) | catalog | Keep the scroll position while changing row density. |
| [settings-full-view](settings-full-view.yaml) | simple_track | Open details in place and leave them via the sidebar. |
| [listening-period](listening-period.yaml) | simple_track | Remember the listening period in an unplayed library. |
| [metadata-validation](metadata-validation.yaml) | simple_track | Recover from invalid numeric input without losing a draft. |
| [metadata-revert](metadata-revert.yaml) | simple_track | Revert a single field while saving another. |
| [metadata-clear](metadata-clear.yaml) | simple_track | Clear an optional value and retain the other numbers. |
| [album-rename](album-rename.yaml) | simple_track | Follow an album rename through an open detail and the grid. |
| [album-batch](album-batch.yaml) | volumes | Write a shared album year while preserving distinct track numbers. |
| [artist-order](artist-order.yaml) | credits | Reorder existing credits and retain both artist links. |
| [artist-rename](artist-rename.yaml) | credits | Rename a shared artist across solo and joint credits. |
| [artist-batch](artist-batch.yaml) | credits | Append a guest to an artist’s tracks with mixed credits. |
| [tag-header](tag-header.yaml) | simple_track | Cancel a rename and save a normalized description. |
| [tag-inline](tag-inline.yaml) | simple_track | Create a tag from a track and reopen it from Home. |
| [tag-album](tag-album.yaml) | volumes | Add an album twice without duplicating membership. |
| [tag-artist](tag-artist.yaml) | volumes | Tag two albums by artist while excluding a third with matching titles. |
| [tag-sort](tag-sort.yaml) | simple_track | Keep different sort orders for a tag and Tracks. |
| [search-history](search-history.yaml) | simple_track | Record opened results and clear recent searches. |
| [search-keyboard](search-keyboard.yaml) | simple_track | Wrap the keyboard selection and open a track’s album. |
| [search-retitle](search-retitle.yaml) | simple_track | Refresh track results after a title edit. |
| [care-dismiss](care-dismiss.yaml) | simple_track | Dismiss a finding temporarily and recover it on rescan. |
| [care-year](care-year.yaml) | simple_track | Enter a missing year locally and verify the remaining findings. |
| [care-order](care-order.yaml) | simple_track | Repair a missing track number through manual track ordering. |
| [navigation-stack](navigation-stack.yaml) | simple_track | Return through nested album and artist details. |
| [navigation-sidebar](navigation-sidebar.yaml) | simple_track | Use search with the sidebar hidden and restore the active tag. |
| [delete-track](delete-track.yaml) | simple_track | Cancel then confirm library deletion and check the tag and catalog. |
| [delete-album](delete-album.yaml) | volumes | Delete one volume and preserve identically titled tracks elsewhere. |
| [remove-cancel](remove-cancel.yaml) | simple_track | Inspect the last-copy warning and keep the local file. |
| [testdata-tags-import](testdata-tags-import.yaml) | testdata (`tags`) | Import real `.m3u8` tags, deduplicate shared tracks across tags, and verify 4000×4000 artwork. |
| [testdata-albums-artwork](testdata-albums-artwork.yaml) | testdata (`full_albums`, `tags`) | Import full albums with shared folder covers, ignore `.pdf`, check 3000×3000 covers and FLAC/MP3 duplicates. |
