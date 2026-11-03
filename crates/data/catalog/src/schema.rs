//! The library database. See ADR 0001 and docs/operations.md.
//!
//! - `operations` is the replicated truth; `observed` keeps each author's
//!   latest `Observed` clock, which untags need.
//! - `tracks`, `tags`, `track_tag_adds`, `devices`, `discovery_secret` and
//!   the tombstones are the projection of the log. Each editable field has a version column (`*_v`): 16 bytes,
//!   timestamp then device id, big-endian, so that SQLite's byte comparison
//!   orders versions.
//! - `albums`, `artists` and the `*_id` columns of `tracks` are computed
//!   locally from the tracks; their ids are local.
//! - `blob_cache` is local: which files this device has. It moves to the
//!   device storage (ADR 0003).

use libsql::Connection;

use crate::CatalogError;

pub const CATALOG_SCHEMA_VERSION: i64 = 6;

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

CREATE TABLE local_device (
    id INTEGER PRIMARY KEY CHECK (id = 1),
    device_id INTEGER NOT NULL,
    device_name TEXT NOT NULL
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
    cover_blob_id TEXT,
    cover_size INTEGER,
    cover_v BLOB NOT NULL,
    listen_count INTEGER NOT NULL DEFAULT 0,
    listening_seconds INTEGER NOT NULL DEFAULT 0,
    artist_id TEXT NOT NULL,
    album_id TEXT,
    created_at_ms INTEGER NOT NULL
);

CREATE TABLE deleted_tracks (id TEXT PRIMARY KEY);

CREATE TABLE tags (
    id TEXT PRIMARY KEY,
    name TEXT NOT NULL,
    name_v BLOB NOT NULL,
    display_name TEXT NOT NULL,
    last_used INTEGER NOT NULL DEFAULT 0,
    sort_by TEXT NOT NULL DEFAULT 'track'
);

CREATE TABLE deleted_tags (id TEXT PRIMARY KEY);

-- Members of the library: the devices that may sync it.
CREATE TABLE devices (
    id INTEGER PRIMARY KEY,
    key BLOB NOT NULL,
    name TEXT NOT NULL,
    name_v BLOB NOT NULL
);

CREATE TABLE removed_devices (id INTEGER PRIMARY KEY);

-- The secret members use to recognize each other on a local network
-- (ADR 0004). At most one row.
CREATE TABLE discovery_secret (
    id INTEGER PRIMARY KEY CHECK (id = 1),
    secret BLOB NOT NULL,
    secret_v BLOB NOT NULL
);

CREATE TABLE track_tag_adds (
    track_id TEXT NOT NULL,
    tag_id TEXT NOT NULL,
    device INTEGER NOT NULL,
    last_add INTEGER NOT NULL,
    PRIMARY KEY (track_id, tag_id, device)
);

CREATE VIEW track_tags AS SELECT DISTINCT track_id, tag_id FROM track_tag_adds;

CREATE TABLE albums (
    id TEXT PRIMARY KEY,
    title TEXT NOT NULL,
    artist_id TEXT NOT NULL,
    year INTEGER,
    cover_art_blob_id TEXT,
    created_at_ms INTEGER NOT NULL
);

CREATE TABLE artists (
    id TEXT PRIMARY KEY,
    name TEXT NOT NULL,
    sort_name TEXT NOT NULL
);

CREATE TABLE blob_cache (
    blob_id TEXT PRIMARY KEY,
    status TEXT NOT NULL,
    local_path TEXT,
    size_bytes INTEGER,
    updated_at_ms INTEGER NOT NULL
);

CREATE INDEX idx_track_tag_adds_tag ON track_tag_adds(tag_id, track_id);
CREATE INDEX idx_tracks_album ON tracks(album_id);
CREATE INDEX idx_tracks_artist ON tracks(artist_id);
CREATE INDEX idx_tracks_artist_name ON tracks(artist);
CREATE INDEX idx_tracks_album_artist ON tracks(album_artist);
CREATE INDEX idx_tracks_blob ON tracks(blob_id);
CREATE INDEX idx_tracks_title ON tracks(title);
CREATE INDEX idx_tags_name ON tags(name);
CREATE INDEX idx_albums_artist_year ON albums(artist_id, year);
CREATE INDEX idx_artists_sort_name ON artists(sort_name);
"#;

/// Tables whose content is the projection of the log; emptied by a rebuild.
pub const PROJECTION_TABLES: &[&str] = &[
    "observed",
    "tracks",
    "deleted_tracks",
    "tags",
    "deleted_tags",
    "track_tag_adds",
    "devices",
    "removed_devices",
    "discovery_secret",
    "albums",
    "artists",
];

const REQUIRED_TABLES: &[&str] = &[
    "schema_meta",
    "library_info",
    "local_device",
    "operations",
    "observed",
    "tracks",
    "deleted_tracks",
    "tags",
    "deleted_tags",
    "track_tag_adds",
    "devices",
    "removed_devices",
    "discovery_secret",
    "albums",
    "artists",
    "blob_cache",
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
