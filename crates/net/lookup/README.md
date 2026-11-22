# tape-lookup

Desktop album date, tracklist and artwork lookup. No catalog, UI or peer-network access.
`tape-app` enables it through its optional `online-lookup` feature.

`Lookup::find_covers_with_progress` searches up to four MusicBrainz releases, then fetches approved
front previews through Cover Art Archive's 250px endpoint. Each preview is published
as soon as it is ready. Only the selected candidate's source is downloaded through
`download_cover` (1200px), reusing the same cache and pacing. Candidates carry their
release identity and provenance. `Lookup::find_album_years` queries release
groups for their first release dates when the user reviews a missing year.
`Lookup::find_album_tracklists_with_progress` searches up to four MusicBrainz releases and
fetches each release's tracklist (`release/{mbid}?inc=recordings`, including multi-disc media
and durations) on explicit user request, publishing each candidate as it arrives.
Local scans never call any lookup.

One process-wide gate serializes traffic at 1.1-second intervals. Every request has
a project User-Agent, bounded response/timeout/redirect handling, and at most one
retry respecting Retry-After on overload. A cooldown over 30 seconds makes every
request fail at once until it ends. Search and negative results are cached on
disk for 24 hours; each write goes through its own temporary file. This is not a global limit across multiple processes sharing
an IP. See ADR 0011 for the policy and upstream documentation.
