# 0011. Metadata editing and library care

- Status: Accepted; desktop editor, local checks, album-year suggestions, track-order editor with MusicBrainz suggestions and explicit artwork search.
  Acoustic fingerprinting and duplicate merging are deferred.
- Date: 2026-11-13

## Context

Metadata is already replicated field by field, while imported audio is normalized
and content-addressed independently of its tags. Desktop users need to edit those
fields and review missing or suspicious information without rewriting audio.
Album and artist identities derive from their names, so metadata edits can regroup
tracks. Library analysis is separate from importing (ADR 0006).

## Decision

The desktop editor edits the eight existing fields, for one or several tracks.
Untouched fields stay unchanged; clearing an optional value is an explicit edit.
Title and artist remain required. Duration, audio identity and listen statistics
are not descriptive metadata and are read-only.

`tape-app` owns the editor API and library checks. `Catalog::edit_tracks` validates
and compares every edited field with its loaded value under the same author lock
used by local writes and replication. Any missing track or differing field rejects
the entire patch. Otherwise only real differences are written as existing
SetTrackField / ClearTrackField operations, in one transaction. No wire-format or
projection rule changes are needed. Value comparison does not detect a change
that was subsequently changed back to the exact loaded value.

Artwork is decoded with allocation/dimension/byte limits, prepared through the
device's optional Importer, and placed in existing content-addressed storage
before publishing cover operations. Peers fetch the images through the existing
member-transfer path: after each sync, every cover a track refers to that the
device lacks is requested ([0005](0005-downloads.md), "Covers"), so edits made
after joining, while a device was offline, or whose first transfer failed all
arrive. Cancelling after preparation can leave an
unreferenced image, as can an interrupted import; it never changes audio.

Library care performs an explicit read-only scan of a catalog snapshot. It groups
missing fields, proposes title cleanup for repeated album phrases, credits and
track numbers, flags an album name
split across album credits (distinct track positions and at most one year, so
two artists' "Greatest Hits" are not flagged), and reports duplicate candidates.
Findings without a proposed change open the metadata editor, except missing track numbers
which open a dedicated per-track order screen (editable track and disc number per row,
saved atomically via `edit_tracks`). Applying, keeping
or skipping a finding advances the review. Analysis lives in `tape-app::care`
and uses `tape-person-name` for personal-name suggestions. Exact matches use the normalized blob across
all metadata. Likely matches use normalized title/artist and known durations no
more than two seconds apart. Duration windows do not chain transitively. These
are candidates, not authority to delete tracks. Review and dismissal are local to
the current UI session. No duplicate entries, tags or listen counts are merged.

`tape-lookup` is an optional desktop HTTP feature of `tape-app`, not a catalog or
peer-network dependency. Mobile builds do not enable it. External public metadata
requests are a separate transport from trusted peer protocols in `tape-network`.

### Public-service citizenship

Artwork search and tracklist lookup start on request. Opening a missing-year finding
automatically searches MusicBrainz release groups for the original year, which the user can
choose or enter manually before saving. Tracklist lookup queries MusicBrainz releases
(`release` search, up to four results, followed by `release/{mbid}?inc=recordings`),
matches local titles locally against remote tracks (preserving multi-disc numbers and
asking the user to disambiguate when equally matched editions disagree), and pre-fills
the track-order screen for review before any write. Only album and artist search text is
sent, one album at a time, with up to four results. Scans and imports never make
these requests. Release data is credited to MusicBrainz and artwork to the
Cover Art Archive; each artwork or release candidate retains its release MBID while choosing.

- HTTPS and a meaningful `Tape/<version> (https://gitlab.com/timete_OS/track)`
  User-Agent identifying the project, without personal library/device data.
- One process-wide serialized gate, at least 1.1 seconds between requests,
  including requests from separate app handles. Different processes/devices can
  share an IP, so overload responses still need handling.
- Cache successful searches and missing artwork responses for 24 hours; image
  bytes are cached locally. A repeated query reuses its cached results.
- Respect Retry-After seconds and HTTP dates on 429/503; retry at most once.
  A delay over 30 seconds is reported immediately and kept: later requests
  fail at once, without waiting, until it ends.
- Bound timeouts, redirect count and response sizes. Redirects may only target
  HTTPS MusicBrainz, Cover Art Archive or Internet Archive hosts.
- Search previews use Cover Art Archive’s 250px endpoint, decoded with bounded
  memory/dimensions and published to the UI one at a time. The selected image
  alone is fetched at 1200px (rather than an unbounded original). Closing the
  search or selecting a candidate cancels remaining preview requests.
- Never submit fingerprints, edits, recordings or user data to these services.

References: [MusicBrainz rate limits](https://musicbrainz.org/doc/MusicBrainz_API/Rate_Limiting),
[release search](https://musicbrainz.org/doc/MusicBrainz_API/Search/ReleaseSearch),
[Cover Art Archive API](https://musicbrainz.org/doc/Cover_Art_Archive/API).

## Consequences

Manual editing works offline and changes synchronize through the existing log.
Suggested edits use the same optimistic patch API. A scan never writes anything
or makes a network call. Online candidates can be absent or ambiguous; local
image selection remains available. Provenance is shown during selection but is
not a new replicated field. Fingerprints, persistent dismissals, provider IDs in
the library, and reversible duplicate merging require later model decisions.

### Artist sort names

Track and album editors expose optional artist and album-artist sort names,
including mixed values and batch changes. Clearing them restores automatic sorting.
Import reads the corresponding audio tags; export writes the explicit values.
Each is an independent replicated field. Name changes preserve explicit sort names.
Absent tags use the displayed name with the existing leading-article rule.
Library care suggests a last-name-first sort key for two-part credits with
missing sort tags when the first word matches a Bloom filter generated from
the CC0 U.S. Social Security Administration forename data at build time
(see the [crate README](../../crates/media/person-name/README.md)). Matching ignores case and accents. The filter
targets a 1% false-positive rate per lookup. Users review suggestions before writing them.
Explicit sort names retain articles. On desktop, the artist page and artist
findings offer a library-wide rename that updates matching track and album
artist credits together.
Artist browsing groups multiple track credits by identity, preferring explicit sort keys to automatic ones. Albums use the same rule.
Among conflicting explicit keys, the minimum wins deterministically.
