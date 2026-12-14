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
the entire patch. Otherwise only real differences are written as
`SetTrackField` operations, in one transaction. Value comparison does not detect a change
that was subsequently changed back to the exact loaded value.

Artwork is decoded with allocation/dimension/byte limits, prepared through the
device's optional Importer, and placed in existing content-addressed storage
before publishing cover operations. Peers fetch the images through the existing
member-transfer path: after each sync, every cover a track refers to that the
device lacks is requested ([0005](0005-downloads.md), "Covers"), so edits made
after joining, while a device was offline, or whose first transfer failed all
arrive. Cancelling after preparation can leave an
unreferenced image, as can an interrupted import; it never changes audio.

Library care performs an explicit read-only scan of a catalog snapshot. Each check
is a module of `tape-app::care` that reads the tracks (or the tracks grouped by
album) and pushes findings; `care::scan` only builds the grouping and calls them:

- Missing album, year, track number and cover, grouped per album.
- Low-resolution covers: a cover under 500 pixels on its shorter side, one finding
  per album and cover. `scan_library` reads the width and height from the header
  of each distinct cover file on the device; covers the device lacks are not
  checked. The cover search then replaces the small cover.
- Title fields: titles of one album that all join the same fields with " - "
  (`01 - U2 - Song`, `Artist - CD01 - Album - 02 - Song`). A position is a credit
  (it matches a track artist or the album artist by spelling key), a disc, a track
  number, or text. One text position is the title; two are the album and the title
  when no track has an album, the one with fewer distinct values being the album.
  A pattern needs at least one credit, disc or number, so classical titles such as
  `Work: Movement - Part` are left alone. The fix fills the title, the missing
  album, track number and, unless each album sits on one disc, the disc number;
  a track number that already differs from the title's cancels the finding.
- Title noise: a phrase shared by all titles of an album (a version label such as
  "(Main Version)" included, but never leaving only a version label or removing a
  guest credit such as "(feat. X)"), a credit, or a track number in a title. Phrases
  are cut at brackets and at dashes, bars and slashes, not at a colon: "Star Wars:
  Main Title" and "Symphony No. 5: I. Allegro" name a work. An album name can
  be part of a title ("Wanderer / Exit" on "Wanderer"), even when repeated across
  the album. It is neither a credit nor a shared phrase to remove. A number joined
  to a word ("8-Bit", "3-D") is a position only when zero-padded or equal to the
  track's. One finding groups the affected tracks on each album. Title fields
  take precedence because they rewrite every title on the album.
- Similar names: artist and album-artist spellings that share a key, and album
  spellings that share a key under one artist (`care::text::name_key`: "Last, First"
  swapped, case, accents, "&"/"and", a leading "The" and punctuation ignored). Each
  group is one finding: its spellings are the choices, with their track counts, and
  the chosen (or typed) one renames every track spelled otherwise. The suggested
  choice is a non-inverted spelling first, then the most tracks, then alphabetical;
  an inverted "Last, First" spelling replaced by a "First Last" name becomes the
  missing sort name.
- Split artists: a track's artist written as several ("Disiz & Theodora"), cut at
  " & ", ", ", " x ", " / ", " and ", " with ", " vs. ", " feat. ", " ft. " and
  " featuring ". Proposed only when a part already is an artist or album artist of
  the library, so "Simon & Garfunkel" stays whole. One finding per name; the fix
  replaces the entry, at its place, by its parts in the track's list
  ([0017](0017-track-artists.md)), without the entry's sort name. Tracks where
  the full split would not fit are skipped. Album artists are never split.
- Title guests: "Song (feat. X)", "[ft. X]", "(with X)" or a trailing " feat. X" move
  to the track's artists; the guest text is cut at the separators of split
  artists ("X, Y & Z" gives three), unless the whole text already is an artist.
  A track whose list has no room for the guest is left alone. One finding per
  album groups tracks whose titles have no other proposed edit. The fix checks
  the artist list even when the guest is already credited, so a change since
  the scan makes the suggestion stale.
- Artist sort names (below), an album name split across album credits (credits
  that differ by spelling key, numbered tracks at distinct positions and at most one
  year, so two artists' "Greatest Hits" are not flagged), and duplicate candidates within one album (by spelling key), since the
  same song on a compilation or a live album is not a duplicate. Exact matches use
  the normalized blob across all other metadata. Likely matches use normalized
  title/artist and known durations no more than two seconds apart. Duration windows do not chain transitively. These
  are candidates, not authority to delete tracks; no duplicate entries, tags or
  listen counts are merged.

A finding carries at most one fix: optimistic `TrackEdit` patches (`changes`,
written as they are) and optionally a typed value (`FixInput`: a label, the
suggested value, a hint, other values to offer, and the `edits` whose new value is
the typed text). The desktop lists the findings in a scrollable, filterable list, as
there are often false positives to skip rather than a sequence to follow. Every card
has one model: the subject and the reason; when the fix has a value, a text field
named for what it is ("Sort name", "Artist name", "Year") filled with the suggestion;
Not a problem, which hides the finding for the current UI session; and one primary
button stating the action ("Set sort name for 3 tracks", "Rename artist for 16
tracks", the count following the typed value), which writes `changes` and the typed
edits through `edit_tracks`, all or nothing, and is off while the text is empty,
invalid or changes nothing, and during a scan. Values to choose from (the spellings of
a name) show as choices under the field. Below the card, the changes that are not
typed (title cleanup, sort names kept) show as before and after. Findings without a
fix open a dedicated screen instead: a per-track order screen for missing track
numbers (editable track and disc number per row, saved atomically via `edit_tracks`),
cover search, or a side-by-side duplicate comparison; a missing year also offers the
MusicBrainz year search. Saving from one of them marks the finding done.
Analysis uses `tape-person-name` for personal-name suggestions.

`tape-lookup` is an optional desktop HTTP feature of `tape-app`, not a catalog or
peer-network dependency. Mobile builds do not enable it. External public metadata
requests are a separate transport from trusted peer protocols in `tape-network`.

### Public-service citizenship

Artwork search and tracklist lookup start on request. Opening a cover screen (a cover
finding in Library care, or the editor's artwork search) searches for artwork at once:
opening it is the request. Opening a missing-year finding
automatically searches MusicBrainz release groups for the original year, which the user can
choose or enter manually before saving. Tracklist lookup queries MusicBrainz releases
(`release` search, up to four results, followed by `release/{mbid}?inc=recordings`),
matches local titles locally against remote tracks (preserving multi-disc numbers and
asking the user to disambiguate when equally matched editions disagree), and pre-fills
the track-order screen for review before any write. Only album and artist search text is
sent, one album at a time, with up to four results. Scans and imports never make
these requests. Release data is credited to MusicBrainz and artwork to the
Cover Art Archive; each release candidate retains its release MBID while choosing.

Artwork search queries three services in parallel: MusicBrainz with the Cover Art
Archive, the Deezer API and the Apple iTunes Search API. They are listed in
`COVER_SOURCES` (`crates/net/lookup`); removing a line disables a source. Each receives
only the artist and album text, with the same User-Agent, and returns up to four
albums, of which only those credited to the searched artist (the credit holds the
name after case and space folding, so "Pink" is not "Pink Floyd") are kept. An error
answer is not cached (Deezer reports its quota in a 200 answer). Every candidate retains its source and that source's album
id while choosing, and the picker names the source on each tile and in its
attribution line (Deezer and Apple Music images are credited by name). A source
that fails does not fail the others: the screen says which could not be reached, and
the search fails only if every source does. Deezer and Apple images come from their
CDNs (`*.dzcdn.net`, `*.mzstatic.com`). Artist photo lookup (`ARTIST_IMAGE_SOURCES`)
queries MusicBrainz/Wikimedia Commons, Deezer, TheAudioDB (`www.theaudiodb.com`,
`r2.theaudiodb.com`) and YouTube Music (`music.youtube.com`,
`lh3.googleusercontent.com`, `yt3.googleusercontent.com`, `yt3.ggpht.com`) in
parallel, keeping only matching artist names.

- HTTPS and a meaningful `Tape/<version> (https://gitlab.com/timete_OS/track)`
  User-Agent identifying the project, without personal library/device data.
- One process-wide serialized gate per service, so sources never wait on each
  other: MusicBrainz, Cover Art Archive and archive.org at least 1.1 seconds
  between requests (MusicBrainz's documented limit), the Deezer API 0.2 seconds
  (documented: 50 requests per 5 seconds), the iTunes API 3 seconds (documented:
  about 20 calls per minute), and the Deezer and Apple image hosts 0.1 seconds each.
  A retry never comes sooner than the gate's interval.
  Gates apply across separate app handles. Different processes/devices can
  share an IP, so overload responses still need handling.
- Cache successful searches and missing artwork responses for 24 hours; image
  bytes are cached locally. A repeated query reuses its cached results.
- Respect Retry-After seconds and HTTP dates on 429/503; retry at most once.
  A delay over 30 seconds is reported immediately and kept: later requests
  fail at once, without waiting, until it ends. Both are kept per gate.
- Bound timeouts, redirect count and response sizes. Redirects may only target
  the HTTPS hosts above (the services, their image CDNs and Internet Archive).
- Search previews use a 250px image (Cover Art Archive’s endpoint, Deezer’s
  `cover_medium`, Apple’s `250x250bb`), decoded with bounded memory/dimensions
  and published to the UI one at a time. The selected image alone is fetched at full
  size (CAA 1200px, Deezer `cover_xl`, Apple 1200px) rather than an unbounded
  original. Closing the search or using a candidate cancels remaining preview requests.
- Each candidate costs one more request: a ranged read (`Range: bytes=0-65535`,
  cached apart from the whole image) of its full image, to show the size the user
  would get. A server that ignores the range is read only up to 64 KiB. A candidate
  whose full image is gone is not shown.
- A candidate that fails (network error, bad JSON, missing image) is skipped and
  counted, and the search goes on; only a source's own search failing makes that
  source unreachable.
- Never submit fingerprints, edits, recordings or user data to these services.

References: [MusicBrainz rate limits](https://musicbrainz.org/doc/MusicBrainz_API/Rate_Limiting),
[release search](https://musicbrainz.org/doc/MusicBrainz_API/Search/ReleaseSearch),
[Cover Art Archive API](https://musicbrainz.org/doc/Cover_Art_Archive/API),
[Deezer API](https://developers.deezer.com/api),
[iTunes Search API](https://performance-partners.apple.com/search-api).

## Consequences

Manual editing works offline and changes synchronize through the existing log.
Suggested edits use the same optimistic patch API. A scan never writes anything
or makes a network call. Online candidates can be absent or ambiguous; local
image selection remains available. Provenance is shown during selection but is
not a new replicated field. Fingerprints, persistent dismissals, provider IDs in
the library, and reversible duplicate merging require later model decisions.

### Artist photos

The desktop metadata editor opens pickers that search MusicBrainz (via artist
`image` and Wikidata `P18`/`P154` relations on Wikimedia Commons) and Deezer in
parallel by the artist name (filtering out unrelated artist recommendations),
using the album artwork preview and download pipeline, and also accept local
images.

The catalog stores two independent photo slots per derived artist id (updated
by `SetArtistField`): a default photo (`Image`, shown as a round avatar in
artist lists and search results) and an optional artist view photo (`Banner`,
shown in the artist view, falling back to the default photo when unset). Both
replicate and devices fetch the artwork blobs after sync. A desktop rename
copies each set slot in the same transaction if the destination lacks it, and
clears the source only when no tracks still use that credit.

Library care also offers an explicit bulk action to automatically fill missing
default artist photos with the first matching Deezer or MusicBrainz result per
artist without touching existing photos or view photos.

### Artist sort names

Track and album editors expose optional artist and album-artist sort names,
including mixed values and batch changes. Clearing them restores automatic sorting.
Import reads the corresponding audio tags; export writes the explicit values.
A track's sort names belong to its artist entries, replaced together with the list
([0017](0017-track-artists.md)); the album artist's is a field of its own. Renaming an
artist preserves explicit sort names. Care sets the sort name of one entry and rewrites the list.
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
