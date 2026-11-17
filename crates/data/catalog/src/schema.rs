//! The library database. See ADR 0001.
//!
//! - `operations` is the replicated truth; `library_info` and `schema_meta`
//!   are written once, when the catalog is created.
//! - `downloading` is the one table neither the log nor the projection
//!   gives: the audio files this device is downloading, a cache of the
//!   device storage's `downloading` rows (ADR 0005), so that a collection's
//!   files are counted in one query. The app fills it when the library
//!   opens and keeps it while it is open; a rebuild leaves it alone.
//! - Every other table is the projection of the log, written by
//!   [`crate::projection`] alone: `observed` (each author's latest
//!   `Observed` clock, which untags need), `tracks`, `tags`,
//!   `track_tag_associations` (which tracks carry which tags), `devices`,
//!   `discovery_secret`, `remote_storage` (which device reported which
//!   audio file; `tracks.availability` is derived from it) and `plays`
//!   (listens and listening time, one row per operation). Each editable
//!   field has a version column (`*_v`): 16 bytes, timestamp then device id,
//!   big-endian, so that SQLite's byte comparison orders versions.
//! - Albums and artists are groupings of tracks: materialized views, which
//!   the database maintains as tracks change. Nothing writes them.
//!   `tracks.artist_id` and `tracks.album_id` are plain columns (a view
//!   cannot be built on generated columns), written with the title, artist,
//!   album and album artist they derive from.
//! - Full-text search is an index over four folded copies of the names
//!   (`tracks.search_*`, see [`crate::search`]).
//! - Which files this device has is not here: the device storage keeps it
//!   for all the libraries of the device (ADR 0003).

use turso::Connection;

use crate::CatalogError;

pub const CATALOG_SCHEMA_VERSION: i64 = 22;

const KEPT_SQL: &str = r#"
CREATE TABLE schema_meta (
    key TEXT PRIMARY KEY,
    value TEXT NOT NULL
);

CREATE TABLE library_info (
    id INTEGER PRIMARY KEY CHECK (id = 1),
    library_id TEXT NOT NULL,
    library_name TEXT NOT NULL,
    created_at_ms INTEGER NOT NULL
);

-- position: local appending order, which is a causal order.
CREATE TABLE operations (
    position INTEGER PRIMARY KEY AUTOINCREMENT,
    device INTEGER NOT NULL,
    sequence INTEGER NOT NULL,
    timestamp INTEGER NOT NULL,
    kind INTEGER NOT NULL,
    body BLOB NOT NULL,
    UNIQUE (device, sequence)
);
"#;

// Made when a catalog opens if missing: it holds nothing to keep.
const DOWNLOADING_SQL: &str = r#"
CREATE TABLE IF NOT EXISTS downloading (blob_id TEXT PRIMARY KEY);
"#;

const PROJECTION_SQL: &str = r#"
CREATE TABLE observed (
    author INTEGER NOT NULL,
    device INTEGER NOT NULL,
    sequence INTEGER NOT NULL,
    PRIMARY KEY (author, device)
);

-- An album is its title and its album artist (the track artist when the
-- track has none).
CREATE TABLE tracks (
    id TEXT PRIMARY KEY,
    blob_id TEXT NOT NULL,
    size INTEGER NOT NULL,
    duration_seconds INTEGER,
    title TEXT NOT NULL,
    title_v BLOB NOT NULL,
    artist TEXT NOT NULL,
    artist_v BLOB NOT NULL,
    album TEXT,
    album_v BLOB NOT NULL,
    album_artist TEXT,
    album_artist_v BLOB NOT NULL,
    track_number INTEGER,
    track_number_v BLOB NOT NULL,
    disc_number INTEGER,
    disc_number_v BLOB NOT NULL,
    year INTEGER,
    year_v BLOB NOT NULL,
    -- 'local' when this device reported having the file (not replicated).
    availability TEXT NOT NULL DEFAULT 'remote' CHECK (availability IN ('local', 'remote')),
    cover_blob_id TEXT,
    cover_size INTEGER,
    cover_v BLOB NOT NULL,
    created_at_ms INTEGER NOT NULL,
    -- Explicit replicated sort names, independent of the displayed credits.
    artist_sort_name TEXT,
    artist_sort_name_v BLOB NOT NULL,
    album_artist_sort_name TEXT,
    album_artist_sort_name_v BLOB NOT NULL,
    -- Derived Unicode keys: automatic names and the optional album override.
    -- Keep the latter even when the album credit is temporarily absent.
    artist_auto_sort TEXT NOT NULL,
    album_artist_auto_sort TEXT,
    album_artist_sort_override TEXT,
    -- Effective keys used by browsing and indexes.
    artist_sort TEXT NOT NULL,
    album_artist_sort TEXT,
    -- Browsing identities, computed by projection with their metadata.
    -- Missing names share reserved groups; the metadata above stays unchanged.
    artist_id TEXT NOT NULL,
    album_id TEXT NOT NULL,
    album_artist_id TEXT,
    -- The names, folded and padded for the search index (`search::indexed`).
    search_title TEXT NOT NULL,
    search_artist TEXT NOT NULL,
    search_album TEXT NOT NULL,
    search_credit TEXT NOT NULL
);

CREATE TABLE tags (
    id TEXT PRIMARY KEY,
    name TEXT NOT NULL,
    name_v BLOB NOT NULL,
    display_name TEXT NOT NULL,
    description TEXT,
    description_v BLOB NOT NULL,
    image_blob_id TEXT,
    image_size INTEGER,
    image_v BLOB NOT NULL,
    last_used INTEGER NOT NULL DEFAULT 0
);

-- Every device that was ever a member of the library. `removed`: no longer
-- a member, for good (ADR 0001, RemoveDevice). `local`: this
-- device, the author of this copy's operations (not replicated).
CREATE TABLE devices (
    id INTEGER PRIMARY KEY,
    key BLOB NOT NULL,
    name TEXT NOT NULL,
    name_v BLOB NOT NULL,
    removed INTEGER NOT NULL DEFAULT 0,
    local INTEGER NOT NULL DEFAULT 0
);

-- The secret members use to recognize each other on a local network
-- (ADR 0004). At most one row.
CREATE TABLE discovery_secret (
    id INTEGER PRIMARY KEY CHECK (id = 1),
    secret BLOB NOT NULL,
    secret_v BLOB NOT NULL
);

-- Which tracks carry which tags: for each (track, tag), the latest addition
-- of each device that added it (ADR 0001, RemoveTagFromTrack).
CREATE TABLE track_tag_associations (
    track_id TEXT NOT NULL,
    tag_id TEXT NOT NULL,
    device INTEGER NOT NULL,
    last_add INTEGER NOT NULL,
    PRIMARY KEY (track_id, tag_id, device)
);

-- Where each track sits in a tag; kept when the track is untagged
-- (ADR 0001, Positions in a tag).
CREATE TABLE track_tag_positions (
    tag_id TEXT NOT NULL,
    track_id TEXT NOT NULL,
    position BLOB NOT NULL,
    position_v BLOB NOT NULL,
    PRIMARY KEY (tag_id, track_id)
);
CREATE INDEX idx_track_tag_positions_order ON track_tag_positions(tag_id, position, track_id);

-- Which device reported having which audio file (ADR 0001, AcquiredFile).
CREATE TABLE remote_storage (
    blob_id TEXT NOT NULL,
    device INTEGER NOT NULL,
    PRIMARY KEY (blob_id, device)
);

-- Albums, artists and tags the user chose to play (ADR 0001, RecordPlayIntent).
-- `id` is the browsing id or the tag id.
CREATE TABLE play_intents (
    kind TEXT NOT NULL CHECK (kind IN ('album', 'artist', 'tag')),
    id TEXT NOT NULL,
    last_played_ms INTEGER NOT NULL,
    PRIMARY KEY (kind, id)
);

-- Listens and listening time, one row per RecordListen or RecordListeningTime
-- (ADR 0001): `id` is the operation's id, `at_ms` its timestamp, the count
-- that does not apply is 0.
CREATE TABLE plays (
    id TEXT PRIMARY KEY,
    track_id TEXT NOT NULL,
    device INTEGER NOT NULL,
    at_ms INTEGER NOT NULL,
    listens INTEGER NOT NULL,
    seconds INTEGER NOT NULL
);
CREATE INDEX idx_plays_track ON plays(track_id);
CREATE INDEX idx_plays_at ON plays(at_ms);

-- A track carries a tag while one addition remains.
CREATE VIEW track_tags AS SELECT DISTINCT track_id, tag_id FROM track_tag_associations;

CREATE UNIQUE INDEX idx_devices_local ON devices(local) WHERE local = 1;
CREATE INDEX idx_track_tag_associations_tag ON track_tag_associations(tag_id, track_id);
CREATE INDEX idx_tracks_album ON tracks(album_id);
CREATE INDEX idx_tracks_artist ON tracks(artist_id);
CREATE INDEX idx_tracks_album_artist ON tracks(album_artist_id);
CREATE INDEX idx_tracks_blob ON tracks(blob_id);
CREATE INDEX idx_tracks_cover ON tracks(cover_blob_id);
CREATE INDEX idx_tracks_availability ON tracks(availability);
-- The default sorts of a track list: their `ORDER BY` reads these in order.
CREATE INDEX idx_tracks_title ON tracks(title COLLATE NOCASE, id);
CREATE INDEX idx_tracks_artist_sort ON tracks(artist_sort, id);
CREATE INDEX idx_tracks_default_sort ON tracks(
    artist_sort, year, album COLLATE NOCASE, disc_number, track_number, id
);
CREATE INDEX idx_tags_name ON tags(name);
"#;

// Year: the earliest of its tracks. Its cover is that of its first track
// (disc, then number) that has one: looked up for the albums a read returns
// (`Catalog::album_covers`), not here.
const ALBUMS_SQL: &str = r#"
CREATE MATERIALIZED VIEW albums AS
SELECT album_id AS id,
       COALESCE(MIN(CASE WHEN trim(album, ' ' || char(9) || char(10) || char(13)) = '' THEN NULL ELSE album END), 'Unknown album') AS title,
       COALESCE(album_artist_id, artist_id) AS artist_id,
       MIN(CASE WHEN COALESCE(album_artist_id, artist_id) = 'unknown-artist' THEN 'Unknown artist' ELSE COALESCE(album_artist, artist) END) AS artist,
       COALESCE(MIN(CASE WHEN album_artist IS NOT NULL THEN album_artist_sort_override
                         WHEN artist_sort_name IS NOT NULL THEN artist_sort END),
                MIN(COALESCE(album_artist_sort, artist_sort))) AS artist_sort,
       MIN(year) AS year,
       MIN(created_at_ms) AS created_at_ms,
       COUNT(*) AS tracks,
       SUM(duration_seconds) AS duration
FROM tracks
GROUP BY album_id, COALESCE(album_artist_id, artist_id);
"#;

// Everyone named as a track's artist or album artist.
const ARTISTS_SQL: &str = r#"
CREATE MATERIALIZED VIEW artists AS
SELECT id, name, COALESCE(MIN(explicit_sort), MIN(sort_name)) AS sort_name FROM (
SELECT artist_id AS id, CASE WHEN artist_id = 'unknown-artist' THEN 'Unknown artist' ELSE artist END AS name, artist_sort AS sort_name, CASE WHEN artist_sort_name IS NOT NULL THEN artist_sort END AS explicit_sort FROM tracks
UNION
SELECT album_artist_id, CASE WHEN album_artist_id = 'unknown-artist' THEN 'Unknown artist' ELSE album_artist END, album_artist_sort, album_artist_sort_override FROM tracks
WHERE album_artist_id IS NOT NULL
) GROUP BY id, name;
"#;

const SEARCH_INDEX_NAME: &str = "tracks_search";

// Trigrams of the folded words, padded at their start (`  f`, ` fo`, `fou`):
// a typo or a half-typed word still shares trigrams with what it means. The
// title weighs twice the rest.
const SEARCH_INDEX_SQL: &str = r#"
CREATE INDEX tracks_search ON tracks
USING fts (search_title, search_artist, search_album, search_credit)
WITH (tokenizer = 'ngram', min_gram = 3, max_gram = 3, weights = 'search_title=2.0')
"#;

/// Tables whose content is the projection of the log; emptied by a rebuild.
pub const PROJECTION_TABLES: &[&str] = &[
    "observed",
    "tracks",
    "tags",
    "track_tag_associations",
    "track_tag_positions",
    "devices",
    "discovery_secret",
    "remote_storage",
    "play_intents",
    "plays",
];

const REQUIRED_TABLES: &[&str] = &[
    "schema_meta",
    "library_info",
    "operations",
    "observed",
    "tracks",
    "tags",
    "track_tag_associations",
    "track_tag_positions",
    "devices",
    "discovery_secret",
    "remote_storage",
    "play_intents",
    "plays",
];

pub async fn initialize(connection: &Connection) -> Result<(), CatalogError> {
    connection.execute_batch(KEPT_SQL).await?;
    create_downloading(connection).await?;
    create_projection(connection).await?;
    create_search_index(connection).await?;
    connection
        .execute(
            "INSERT INTO schema_meta (key, value) VALUES ('catalog_schema_version', ?1)",
            [CATALOG_SCHEMA_VERSION.to_string()],
        )
        .await?;
    Ok(())
}

/// The projection's tables, views and indexes, but the search index: a
/// rebuild creates that one after the replay.
async fn create_projection(connection: &Connection) -> Result<(), CatalogError> {
    connection.execute_batch(PROJECTION_SQL).await?;
    connection.execute_batch(ALBUMS_SQL).await?;
    connection.execute_batch(ARTISTS_SQL).await?;
    Ok(())
}

pub(crate) async fn create_downloading(connection: &Connection) -> Result<(), CatalogError> {
    connection.execute_batch(DOWNLOADING_SQL).await?;
    Ok(())
}

pub(crate) async fn create_search_index(connection: &Connection) -> Result<(), CatalogError> {
    connection.execute(SEARCH_INDEX_SQL, ()).await?;
    Ok(())
}

pub(crate) async fn drop_search_index(connection: &Connection) -> Result<(), CatalogError> {
    connection
        .execute(&format!("DROP INDEX {SEARCH_INDEX_NAME}"), ())
        .await?;
    Ok(())
}

/// An error unless this is a catalog of this schema version. Schema changes
/// require recreating libraries; catalogs are never migrated.
pub async fn validate(connection: &Connection) -> Result<(), CatalogError> {
    for table in REQUIRED_TABLES {
        let mut rows = connection
            .query(
                "SELECT 1 FROM sqlite_schema WHERE type = 'table' AND name = ?1 LIMIT 1",
                [*table],
            )
            .await?;
        if rows.next().await?.is_none() {
            return Err(CatalogError::Schema(format!(
                "not a catalog of this version: table {table} is missing"
            )));
        }
    }
    let mut rows = connection
        .query(
            "SELECT value FROM schema_meta WHERE key = 'catalog_schema_version'",
            (),
        )
        .await?;
    let version: String = match rows.next().await? {
        Some(row) => row.get(0)?,
        None => String::new(),
    };
    if version != CATALOG_SCHEMA_VERSION.to_string() {
        return Err(CatalogError::Schema(format!(
            "catalog schema version {version:?} is not supported by this build; expected {CATALOG_SCHEMA_VERSION}"
        )));
    }
    Ok(())
}
