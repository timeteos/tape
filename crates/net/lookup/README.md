# tape-lookup

Desktop album date, tracklist and artwork lookup. No catalog, UI or peer-network access.
`tape-app` enables it through its optional `online-lookup` feature.

`Lookup::find_covers_with_progress` searches every service in `COVER_SOURCES` in parallel
(remove a line to disable one): up to four MusicBrainz releases with their approved Cover
Art Archive front, and up to four albums each from the Deezer and iTunes search APIs, the
latter two kept only for the searched artist. Each 250px preview is published as soon as
it is ready, with the pixel size of its full image, read from the first 64 KiB of that
image (a ranged request). A candidate that cannot be loaded is skipped and counted in the
summary, and a source that fails is listed as unreachable; only every source failing is an
error. Only the selected candidate's image is downloaded through `download_cover`,
reusing the same cache and pacing. Candidates carry their source and its album id as
provenance. `Lookup::find_album_years` queries release
groups for their first release dates when the user reviews a missing year.
`Lookup::find_album_tracklists_with_progress` searches up to four MusicBrainz releases and
fetches each release's tracklist (`release/{mbid}?inc=recordings`, including multi-disc media
and durations) on explicit user request, publishing each candidate as it arrives.
Local scans never call any lookup.

One process-wide gate per service serializes its traffic: 1.1 seconds for MusicBrainz, Cover
Art Archive and archive.org, 0.2 for the Deezer API, 3 for the iTunes API, 0.1 for their
image hosts. Every request has
a project User-Agent, bounded response/timeout/redirect handling, and at most one
retry respecting Retry-After on overload. A cooldown over 30 seconds makes every
request fail at once until it ends. Search and negative results are cached on
disk for 24 hours; each write goes through its own temporary file. This is not a global limit across multiple processes sharing
an IP. See ADR 0011 for the policy and upstream documentation.
