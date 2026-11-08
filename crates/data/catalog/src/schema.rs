//! The library database. See ADR 0001.
//!
//! - `operations` is the replicated truth; `library_info` and `schema_meta`
//!   are written once, when the catalog is created.
//! - Every other table is the projection of the log, written by
//!   [`crate::projection`] alone: `observed` (each author's latest
//!   `Observed` clock, which untags need), `tracks`, `tags`,
//!   `track_tag_associations` (which tracks carry which tags), `devices`,
//!   `discovery_secret` and `remote_storage` (which device reported which
//!   audio file; `tracks.availability` is derived from it). Each editable
//!   field has a version column (`*_v`): 16 bytes, timestamp then device id,
//!   big-endian, so that SQLite's byte comparison orders versions.
//! - Albums and artists are groupings of tracks: views, and generated
//!   columns of `tracks` (`artist_id`, `album_id`). Nothing writes them.
//! - Which files this device has is not here: the device storage keeps it
//!   for all the libraries of the device (ADR 0003).

use libsql::Connection;

use crate::CatalogError;

pub const CATALOG_SCHEMA_VERSION: i64 = 12;

const SCHEMA_SQL: &str = r#"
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
    listen_count INTEGER NOT NULL DEFAULT 0,
    listening_seconds INTEGER NOT NULL DEFAULT 0,
    created_at_ms INTEGER NOT NULL,
    -- How the artist and album artist sort (trimmed, Unicode lower case).
    artist_sort TEXT NOT NULL,
    album_artist_sort TEXT,
    artist_id TEXT GENERATED ALWAYS AS ('artist:' || artist) VIRTUAL,
    album_id TEXT GENERATED ALWAYS AS (
        CASE WHEN album IS NULL THEN NULL
        ELSE 'album:' || json_array(COALESCE(album_artist, artist), album) END
    ) VIRTUAL
);

CREATE TABLE tags (
    id TEXT PRIMARY KEY,
    name TEXT NOT NULL,
    name_v BLOB NOT NULL,
    display_name TEXT NOT NULL,
    last_used INTEGER NOT NULL DEFAULT 0,
    sort_by TEXT NOT NULL DEFAULT 'track'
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

-- Which device reported having which audio file (ADR 0001, AcquiredFile).
CREATE TABLE remote_storage (
    blob_id TEXT NOT NULL,
    device INTEGER NOT NULL,
    PRIMARY KEY (blob_id, device)
);

-- A track carries a tag while one addition remains.
CREATE VIEW track_tags AS SELECT DISTINCT track_id, tag_id FROM track_tag_associations;

-- Year: the earliest of its tracks. Cover: that of its first track (disc,
-- then number) that has one.
CREATE VIEW albums AS
SELECT grouped.album_id AS id,
       grouped.album AS title,
       'artist:' || COALESCE(grouped.album_artist, grouped.artist) AS artist_id,
       COALESCE(grouped.album_artist, grouped.artist) AS artist,
       COALESCE(grouped.album_artist_sort, grouped.artist_sort) AS artist_sort,
       MIN(grouped.year) AS year,
       (SELECT covered.cover_blob_id FROM tracks covered
        WHERE covered.album_id = grouped.album_id AND covered.cover_blob_id IS NOT NULL
        ORDER BY covered.disc_number, covered.track_number, covered.id LIMIT 1)
           AS cover_art_blob_id,
       MIN(grouped.created_at_ms) AS created_at_ms
FROM tracks grouped
WHERE grouped.album_id IS NOT NULL
GROUP BY grouped.album_id;

-- Everyone named as a track's artist or album artist.
CREATE VIEW artists AS
SELECT 'artist:' || name AS id, name, sort_name
FROM (SELECT artist AS name, artist_sort AS sort_name FROM tracks
      UNION
      SELECT album_artist, album_artist_sort FROM tracks WHERE album_artist IS NOT NULL);

CREATE UNIQUE INDEX idx_devices_local ON devices(local) WHERE local = 1;
CREATE INDEX idx_track_tag_associations_tag ON track_tag_associations(tag_id, track_id);
CREATE INDEX idx_tracks_album ON tracks(album_id);
CREATE INDEX idx_tracks_artist ON tracks(artist_id);
CREATE INDEX idx_tracks_artist_name ON tracks(artist);
CREATE INDEX idx_tracks_album_artist ON tracks(album_artist);
CREATE INDEX idx_tracks_blob ON tracks(blob_id);
CREATE INDEX idx_tracks_availability ON tracks(availability);
CREATE INDEX idx_tracks_title ON tracks(title);
CREATE INDEX idx_tags_name ON tags(name);
"#;

/// Tables whose content is the projection of the log; emptied by a rebuild.
pub const PROJECTION_TABLES: &[&str] = &[
    "observed",
    "tracks",
    "tags",
    "track_tag_associations",
    "devices",
    "discovery_secret",
    "remote_storage",
];

const REQUIRED_TABLES: &[&str] = &[
    "schema_meta",
    "library_info",
    "operations",
    "observed",
    "tracks",
    "tags",
    "track_tag_associations",
    "devices",
    "discovery_secret",
    "remote_storage",
];

pub async fn initialize(connection: &Connection) -> Result<(), CatalogError> {
    connection.execute_batch(SCHEMA_SQL).await?;
    connection
        .execute(
            "INSERT INTO schema_meta (key, value) VALUES ('catalog_schema_version', ?1)",
            [CATALOG_SCHEMA_VERSION.to_string()],
        )
        .await?;
    Ok(())
}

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
