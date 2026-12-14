//! The library database. See ADR 0001.
//!
//! - Every table is `STRICT` (boolean columns are `INTEGER` checked to 0 or 1).
//! - `operations` is the replicated truth; `library_info` and `schema_meta`
//!   are written once, when the catalog is created.
//! - What this device has, a cache of the device storage (ADR 0003, ADR
//!   0005), so that a collection's files are counted in one query. The app
//!   sets it when the library opens and keeps it while it is open; a rebuild
//!   leaves it alone:
//!   - `downloading` and `pending_downloads`: the audio files this device is
//!     downloading, or waits to;
//!   - `tracks.on_device` (0 or 1): this device has the track's audio file.
//!     The projection gives a new track its first value (1 if this device
//!     reported having the file) and never changes it after: files arrive
//!     and leave before this device tells the others (`AcquiredFiles` and
//!     `ReleasedFiles`), and the screen follows them at once. It is a column
//!     of `tracks`, not a table, because the album and artist views count it.
//! - Every other table is the projection of the log, written by
//!   [`crate::projection`] alone: `observed` (each author's latest
//!   `Observed` clock, which untags need), `tracks`, `tags`,
//!   `track_tag_associations` (which tracks carry which tags), `devices`,
//!   `discovery_secret`, `remote_storage` (which device reported which
//!   audio file) and `plays`
//!   (listens and listening time, one row per operation). Each editable
//!   field has a version column (`*_v`): 16 bytes, timestamp then device id,
//!   big-endian, so that SQLite's byte comparison orders versions.
//! - Albums and artists are groupings of tracks: materialized views, which
//!   the database maintains as tracks change. Nothing writes them.
//!   `tracks.album_id`, the ids and sort keys of the artist slots
//!   (`artist_id_n`, `artist_sort_n`) and `tracks.credit_sort` are plain
//!   columns (a view cannot be built on generated columns), written with the
//!   artists, album and album artist they derive from. The artist list of a
//!   track is held in eight slots (ADR 0017); the `artists` and
//!   `artist_files` views are a UNION of them.
//! - Full-text search is an index over `search_entries` (one row per track,
//!   album and artist, see [`crate::search`]).
//! - Which files this device has is not here: the device storage keeps it
//!   for all the libraries of the device (ADR 0003).

use std::sync::Arc;
use tape_core::ops::MAX_TRACK_ARTISTS;
use turso::Connection;

use crate::{CatalogError, grouping};

pub const CATALOG_SCHEMA_VERSION: i64 = 1;

#[derive(toasty::Model)]
#[table = "schema_meta"]
pub(crate) struct SchemaMeta {
    #[key]
    pub(crate) key: String,
    pub(crate) value: String,
}

#[derive(toasty::Model)]
#[table = "library_info"]
pub(crate) struct LibraryRow {
    #[key]
    pub(crate) id: i64,
    pub(crate) library_id: String,
    pub(crate) library_name: String,
    pub(crate) created_at_ms: i64,
}

/// Local append order is causal order.
#[derive(toasty::Model)]
#[table = "operations"]
#[unique(device, sequence)]
pub(crate) struct OperationRow {
    #[key]
    #[auto(increment)]
    pub(crate) position: i64,
    pub(crate) device: i64,
    pub(crate) sequence: i64,
    pub(crate) timestamp: i64,
    pub(crate) kind: i64,
    pub(crate) body: Vec<u8>,
}

#[derive(toasty::Model)]
#[table = "observed"]
#[key(author, device)]
pub(crate) struct Observed {
    pub(crate) author: i64,
    pub(crate) device: i64,
    pub(crate) sequence: i64,
}

#[derive(toasty::Model)]
#[table = "tracks"]
#[index(blob_id, name = "idx_tracks_blob")]
pub(crate) struct Track {
    #[key]
    pub(crate) id: String,
    pub(crate) blob_id: String,
    pub(crate) size: i64,
    pub(crate) duration_seconds: i64,
    // Integrated loudness in hundredths of LUFS (NULL: there is none), with
    // its version. An empty version, lower than any other: not measured yet
    // (ADR 0007).
    pub(crate) loudness: Option<i64>,
    pub(crate) loudness_v: Vec<u8>,
    // The Elo rating the user's duels gave and their number (both NULL: it
    // never dueled), with their version, empty until the first duel.
    pub(crate) elo: Option<i64>,
    pub(crate) elo_duels: Option<i64>,
    pub(crate) elo_v: Vec<u8>,
    pub(crate) listens: i64,
    pub(crate) title: String,
    pub(crate) title_v: Vec<u8>,
    // The artist list, one version for all of it (ADR 0017).
    pub(crate) artists_v: Vec<u8>,
    pub(crate) album: Option<String>,
    pub(crate) album_v: Vec<u8>,
    pub(crate) album_artist: Option<String>,
    pub(crate) album_artist_v: Vec<u8>,
    pub(crate) lyrics: Option<String>,
    pub(crate) timed_lyrics: Option<Vec<u8>>,
    pub(crate) track_number: Option<i64>,
    pub(crate) track_number_v: Vec<u8>,
    pub(crate) disc_number: Option<i64>,
    pub(crate) disc_number_v: Vec<u8>,
    pub(crate) year: Option<i64>,
    pub(crate) album_year: Option<i64>,
    pub(crate) year_v: Vec<u8>,
    // Whether this device has the audio file, kept by the app (see the
    // module's docs). SQLite stores it as 0 or 1.
    pub(crate) on_device: bool,
    pub(crate) cover_blob_id: Option<String>,
    pub(crate) cover_size: Option<i64>,
    pub(crate) cover_v: Vec<u8>,
    pub(crate) created_at_ms: i64,
    // The explicit replicated sort name of the album artist.
    pub(crate) album_artist_sort_name: Option<String>,
    pub(crate) album_artist_sort_name_v: Vec<u8>,
    // Derived Unicode keys: the automatic key of the album artist and its
    // optional explicit one. Keep the latter even when the album artist is
    // temporarily absent.
    pub(crate) album_artist_auto_sort: Option<String>,
    pub(crate) album_artist_sort_override: Option<String>,
    // Effective key of the album artist, and the one track lists sort by: the
    // album credit's (album artist, else artist 1).
    pub(crate) album_artist_sort: Option<String>,
    pub(crate) credit_sort: String,
    // Browsing identities, computed by projection with their metadata.
    // Missing names share reserved groups; the metadata above stays unchanged.
    pub(crate) album_id: String,
    pub(crate) album_artist_id: Option<String>,
    // The artist list in eight slots, written with `artists_v`. Per slot: the
    // name, its browsing id (`artist_id_1` is `unknown-artist` for an empty
    // list), the explicit sort name and the sort key. NULL past the list's
    // end. An index per `artist_id_n` serves the artist filters.
    pub(crate) artist_1: Option<String>,
    pub(crate) artist_id_1: String,
    pub(crate) artist_sort_name_1: Option<String>,
    pub(crate) artist_sort_1: String,
    pub(crate) artist_2: Option<String>,
    pub(crate) artist_id_2: Option<String>,
    pub(crate) artist_sort_name_2: Option<String>,
    pub(crate) artist_sort_2: Option<String>,
    pub(crate) artist_3: Option<String>,
    pub(crate) artist_id_3: Option<String>,
    pub(crate) artist_sort_name_3: Option<String>,
    pub(crate) artist_sort_3: Option<String>,
    pub(crate) artist_4: Option<String>,
    pub(crate) artist_id_4: Option<String>,
    pub(crate) artist_sort_name_4: Option<String>,
    pub(crate) artist_sort_4: Option<String>,
    pub(crate) artist_5: Option<String>,
    pub(crate) artist_id_5: Option<String>,
    pub(crate) artist_sort_name_5: Option<String>,
    pub(crate) artist_sort_5: Option<String>,
    pub(crate) artist_6: Option<String>,
    pub(crate) artist_id_6: Option<String>,
    pub(crate) artist_sort_name_6: Option<String>,
    pub(crate) artist_sort_6: Option<String>,
    pub(crate) artist_7: Option<String>,
    pub(crate) artist_id_7: Option<String>,
    pub(crate) artist_sort_name_7: Option<String>,
    pub(crate) artist_sort_7: Option<String>,
    pub(crate) artist_8: Option<String>,
    pub(crate) artist_id_8: Option<String>,
    pub(crate) artist_sort_name_8: Option<String>,
    pub(crate) artist_sort_8: Option<String>,
}

/// One row per searchable entity (artist, album, track), indexed by
/// `search_entries_fts` so a single full-text query ranks all three.
#[derive(toasty::Model)]
#[table = "search_entries"]
pub(crate) struct SearchEntry {
    /// `'track:' || id`, `'album:' || album_id`, or `'artist:' || artist_id`.
    #[key]
    pub(crate) key: String,
    pub(crate) kind: String,
    pub(crate) entity_id: String,
    pub(crate) search_text: String,
}

#[derive(toasty::Model)]
#[table = "tags"]
#[index(name, name = "idx_tags_name")]
pub(crate) struct Tag {
    #[key]
    pub(crate) id: String,
    pub(crate) name: String,
    pub(crate) name_v: Vec<u8>,
    pub(crate) display_name: String,
    pub(crate) description: Option<String>,
    pub(crate) description_v: Vec<u8>,
    pub(crate) image_blob_id: String,
    pub(crate) image_size: i64,
    pub(crate) image_v: Vec<u8>,
    pub(crate) last_used: i64,
}

/// Includes removed memberships. One row identifies this copy’s local device.
#[derive(toasty::Model)]
#[table = "devices"]
pub(crate) struct Device {
    pub(crate) platform: Option<i64>,
    #[key]
    pub(crate) id: i64,
    pub(crate) key: Vec<u8>,
    pub(crate) name: String,
    pub(crate) name_v: Vec<u8>,
    pub(crate) removed: i64,
    pub(crate) local: i64,
}

#[derive(toasty::Model)]
#[table = "discovery_secret"]
pub(crate) struct DiscoverySecret {
    #[key]
    pub(crate) id: i64,
    pub(crate) secret: Vec<u8>,
    pub(crate) secret_v: Vec<u8>,
}

/// One row per device that added the tag to this track.
#[derive(toasty::Model)]
#[table = "track_tag_associations"]
#[index(tag_id, track_id, name = "idx_track_tag_associations_tag")]
#[key(track_id, tag_id, device)]
pub(crate) struct TrackTagAssociation {
    pub(crate) track_id: String,
    pub(crate) tag_id: String,
    pub(crate) device: i64,
    pub(crate) last_add: i64,
}

/// The position survives removal of the tag from the track.
#[derive(toasty::Model)]
#[table = "track_tag_positions"]
#[index(tag_id, position, track_id, name = "idx_track_tag_positions_order")]
#[key(tag_id, track_id)]
pub(crate) struct TrackTagPosition {
    pub(crate) tag_id: String,
    pub(crate) track_id: String,
    pub(crate) position: Vec<u8>,
    pub(crate) position_v: Vec<u8>,
}

#[derive(toasty::Model)]
#[table = "remote_storage"]
#[key(blob_id, device)]
pub(crate) struct RemoteStorage {
    pub(crate) blob_id: String,
    pub(crate) device: i64,
}

#[derive(toasty::Model)]
#[table = "artist_images"]
#[index(image_blob_id, name = "idx_artist_image_blob")]
#[index(banner_blob_id, name = "idx_artist_banner_blob")]
pub(crate) struct ArtistImage {
    #[key]
    pub(crate) artist_id: String,
    pub(crate) image_blob_id: Option<String>,
    pub(crate) image_size: Option<i64>,
    pub(crate) image_v: Vec<u8>,
    pub(crate) banner_blob_id: Option<String>,
    pub(crate) banner_size: Option<i64>,
    pub(crate) banner_v: Vec<u8>,
}

/// The id is an album, artist, or tag browsing id.
#[derive(toasty::Model)]
#[table = "play_intents"]
#[key(kind, id)]
pub(crate) struct PlayIntent {
    pub(crate) kind: String,
    pub(crate) id: String,
    pub(crate) last_played_ms: i64,
}

/// One row per `RecordPlay` operation (one listen, with whole seconds heard).
#[derive(toasty::Model)]
#[table = "plays"]
#[index(track_id, name = "idx_plays_track")]
#[index(at_ms, name = "idx_plays_at")]
pub(crate) struct Play {
    #[key]
    pub(crate) id: String,
    pub(crate) track_id: String,
    pub(crate) device: i64,
    pub(crate) at_ms: i64,
    pub(crate) seconds: i64,
}

pub(crate) async fn attach(connection: Arc<Connection>) -> Result<toasty::Db, CatalogError> {
    Ok(tape_db::attach(
        connection,
        toasty::models!(
            SchemaMeta,
            LibraryRow,
            OperationRow,
            Observed,
            Track,
            Tag,
            Device,
            DiscoverySecret,
            TrackTagAssociation,
            TrackTagPosition,
            RemoteStorage,
            PlayIntent,
            ArtistImage,
            Play,
            SearchEntry
        ),
    )
    .await?)
}

// Recreate these device-local tables if they are missing when a catalog is opened.
const DOWNLOADING_SQL: &str =
    "CREATE TABLE IF NOT EXISTS downloading (blob_id TEXT PRIMARY KEY NOT NULL) STRICT";
const PENDING_DOWNLOADS_SQL: &str =
    "CREATE TABLE IF NOT EXISTS pending_downloads (blob_id TEXT PRIMARY KEY NOT NULL) STRICT";
const SEARCH_HISTORY_SQL: &str = "CREATE TABLE IF NOT EXISTS search_history (\
    kind TEXT NOT NULL CHECK (kind IN ('track', 'album', 'artist')), \
    entity_id TEXT NOT NULL, \
    used_at_ms INTEGER NOT NULL, \
    PRIMARY KEY (kind, entity_id)\
) STRICT";

const NATIVE_SQL: &str = r#"
-- A track carries a tag while one addition remains.
CREATE VIEW track_tags AS SELECT DISTINCT track_id, tag_id FROM track_tag_associations;

CREATE UNIQUE INDEX idx_devices_local ON devices(local) WHERE local = 1;
"#;

// Browsing indexes built after a bulk fill. The blob index, a model index,
// stays in place.
const TRACK_INDEXES_SQL: &str = r#"
CREATE INDEX idx_tracks_album_artist ON tracks(album_artist_id);
CREATE INDEX idx_tracks_cover ON tracks(cover_blob_id);
CREATE INDEX idx_tracks_on_device ON tracks(on_device);
CREATE INDEX idx_tracks_credit_sort ON tracks(credit_sort, id);
CREATE INDEX idx_tracks_title ON tracks(title COLLATE NOCASE, id);
CREATE INDEX idx_tracks_album ON tracks(album_id, disc_number, track_number, title COLLATE NOCASE, id);
CREATE INDEX idx_tracks_album_cover ON tracks(album_id, disc_number, track_number, id)
    WHERE cover_blob_id IS NOT NULL;
CREATE INDEX idx_tracks_default_sort ON tracks(
    credit_sort, album_year, album COLLATE NOCASE, album_id, disc_number, track_number, id
);
CREATE INDEX idx_tracks_listens ON tracks(listens, id);
CREATE INDEX idx_tracks_unmeasured ON tracks(id)
    WHERE on_device = 1 AND loudness_v = X'';

"#;

// The album credit is the album artist, else artist 1. Year: the earliest of
// its tracks. Its cover is that of its first track (disc, then number) that
// has one: looked up for the albums a read returns (`Catalog::album_covers`),
// not here.
const ALBUMS_SQL: &str = r#"
CREATE MATERIALIZED VIEW albums AS
SELECT album_id AS id,
       COALESCE(MIN(CASE WHEN trim(album, ' ' || char(9) || char(10) || char(13)) = '' THEN NULL ELSE album END), 'Unknown album') AS title,
       COALESCE(album_artist_id, artist_id_1) AS artist_id,
       MIN(CASE WHEN COALESCE(album_artist_id, artist_id_1) = 'unknown-artist' THEN 'Unknown artist' ELSE COALESCE(album_artist, artist_1) END) AS artist,
       COALESCE(MIN(CASE WHEN album_artist IS NOT NULL THEN album_artist_sort_override
                         WHEN artist_sort_name_1 IS NOT NULL THEN artist_sort_1 END),
                MIN(credit_sort)) AS artist_sort,
       MIN(year) AS year,
       MIN(created_at_ms) AS created_at_ms,
       COUNT(*) AS tracks,
       SUM(duration_seconds) AS duration,
       SUM(on_device) AS local_tracks,
       SUM(size) AS bytes,
       SUM(CASE WHEN on_device = 1 THEN size ELSE 0 END) AS local_bytes
FROM tracks
GROUP BY album_id, COALESCE(album_artist_id, artist_id_1);
"#;

/// One `SELECT` per slot of the artist list, each over the rows where that
/// slot is filled (slot 1 always is: the unknown artist of an empty list).
fn per_slot(select: impl Fn(usize) -> String, join: &str) -> String {
    (1..=MAX_TRACK_ARTISTS)
        .map(|n| {
            let id = grouping::slot("artist_id", n);
            format!("{} FROM tracks WHERE {id} IS NOT NULL", select(n))
        })
        .collect::<Vec<_>>()
        .join(join)
}

// Everyone named in a track's artist list or as album artist: a UNION of the
// eight slots and the album artist. An explicit sort name wins over an
// automatic key.
fn artists_sql() -> String {
    let slots = per_slot(
        |n| {
            let id = grouping::slot("artist_id", n);
            let name = grouping::slot("artist", n);
            let sort = grouping::slot("artist_sort", n);
            let explicit = grouping::slot("artist_sort_name", n);
            format!(
                "SELECT {id} AS id, CASE WHEN {id} = 'unknown-artist' THEN 'Unknown artist' ELSE {name} END AS name, \
                 {sort} AS sort_name, CASE WHEN {explicit} IS NOT NULL THEN {sort} END AS explicit_sort"
            )
        },
        "\nUNION\n",
    );
    format!(
        "CREATE MATERIALIZED VIEW artists AS
SELECT id, name, COALESCE(MIN(explicit_sort), MIN(sort_name)) AS sort_name FROM (
{slots}
UNION
SELECT album_artist_id, album_artist, album_artist_sort, album_artist_sort_override FROM tracks
WHERE album_artist_id IS NOT NULL
) GROUP BY id, name;"
    )
}

// Per artist, the tracks that name it in any slot: a track with two artists
// counts for both. One row per (artist, track): a list holds no name twice.
fn artist_files_sql() -> String {
    let slots = per_slot(
        |n| {
            let id = grouping::slot("artist_id", n);
            format!("SELECT {id} AS id, on_device, size")
        },
        "\nUNION ALL\n",
    );
    format!(
        "CREATE MATERIALIZED VIEW artist_files AS
SELECT id, COUNT(*) AS tracks,
       SUM(on_device) AS local_tracks,
       SUM(size) AS bytes,
       SUM(CASE WHEN on_device = 1 THEN size ELSE 0 END) AS local_bytes
FROM (
{slots}
) GROUP BY id;"
    )
}

/// One index per `artist_id_n`: what the artist filters search.
fn artist_indexes_sql() -> String {
    (1..=MAX_TRACK_ARTISTS)
        .map(|n| {
            format!(
                "CREATE INDEX {} ON tracks({});",
                artist_index_name(n),
                grouping::slot("artist_id", n)
            )
        })
        .collect::<Vec<_>>()
        .join("\n")
}

fn artist_index_name(n: usize) -> String {
    format!("idx_tracks_artist_id_{n}")
}

const SEARCH_INDEX_NAME: &str = "search_entries_fts";

// Trigrams of the folded words, padded at their start (`  f`, ` fo`, `fou`):
// a typo or a half-typed word still shares trigrams with what it means. One
// column holds every entity's folded names so artists, albums and tracks share
// one IDF and BM25 length normalization ranks shorter exact names first
// (artist > album > track on an artist query, album > track on an album query).
const SEARCH_INDEX_SQL: &str = r#"
CREATE INDEX search_entries_fts ON search_entries
USING fts (search_text)
WITH (tokenizer = 'ngram', min_gram = 3, max_gram = 3)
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
    "artist_images",
    "plays",
    "search_entries",
];

fn table_check(table: &str) -> Option<&'static str> {
    match table {
        "library_info" | "discovery_secret" => Some("id = 1"),
        "play_intents" => Some("kind IN ('album', 'artist', 'tag')"),
        "search_entries" => Some("kind IN ('track', 'album', 'artist')"),
        // `tape_core::ops::MAX_TAG_NAME_CHARS`; SQLite's `length` counts
        // characters of a text.
        "tags" => Some("length(name) <= 64"),
        _ => None,
    }
}

pub async fn initialize(connection: &Connection, db: &toasty::Db) -> Result<(), CatalogError> {
    let tx = connection.unchecked_transaction().await?;
    tape_db::create_tables(&tx, db, table_check).await?;
    create_local_tables(&tx).await?;
    tx.execute_batch(NATIVE_SQL).await?;
    create_track_indexes(&tx).await?;
    create_views(&tx).await?;
    create_search_index(&tx).await?;
    tx.execute(
        "INSERT INTO schema_meta (key, value) VALUES ('catalog_schema_version', ?1)",
        [CATALOG_SCHEMA_VERSION.to_string()],
    )
    .await?;
    tx.commit().await?;
    Ok(())
}

pub(crate) async fn create_local_tables(connection: &Connection) -> Result<(), CatalogError> {
    connection.execute(DOWNLOADING_SQL, ()).await?;
    connection.execute(PENDING_DOWNLOADS_SQL, ()).await?;
    connection.execute(SEARCH_HISTORY_SQL, ()).await?;
    Ok(())
}

pub(crate) async fn create_search_index(connection: &Connection) -> Result<(), CatalogError> {
    connection.execute(SEARCH_INDEX_SQL, ()).await?;
    Ok(())
}

pub(crate) async fn begin_bulk(connection: &Connection) -> Result<(), CatalogError> {
    connection
        .execute(
            "INSERT INTO schema_meta (key, value) VALUES ('bulk_fill', '1')",
            (),
        )
        .await?;
    connection
        .execute(&format!("DROP INDEX {SEARCH_INDEX_NAME}"), ())
        .await?;
    let artist_indexes: String = (1..=MAX_TRACK_ARTISTS)
        .map(|n| format!("DROP INDEX {};", artist_index_name(n)))
        .collect();
    connection.execute_batch(&artist_indexes).await?;
    connection
        .execute_batch(
            "DROP VIEW albums;
         DROP VIEW artists;
         DROP VIEW artist_files;
         DROP INDEX idx_tracks_album_artist;
         DROP INDEX idx_tracks_cover;
         DROP INDEX idx_tracks_on_device;
         DROP INDEX idx_tracks_credit_sort;
         DROP INDEX idx_tracks_title;
         DROP INDEX idx_tracks_album;
         DROP INDEX idx_tracks_album_cover;
         DROP INDEX idx_tracks_default_sort;
         DROP INDEX idx_tracks_listens;
         DROP INDEX idx_tracks_unmeasured;",
        )
        .await?;
    Ok(())
}

pub(crate) async fn is_bulk(connection: &Connection) -> Result<bool, CatalogError> {
    let mut rows = connection
        .prepare_cached("SELECT 1 FROM schema_meta WHERE key = 'bulk_fill'")
        .await?
        .query(())
        .await?;
    Ok(rows.next().await?.is_some())
}

pub(crate) async fn create_track_indexes(connection: &Connection) -> Result<(), CatalogError> {
    connection.execute_batch(TRACK_INDEXES_SQL).await?;
    connection.execute_batch(&artist_indexes_sql()).await?;
    Ok(())
}

pub(crate) async fn create_views(connection: &Connection) -> Result<(), CatalogError> {
    connection.execute_batch(ALBUMS_SQL).await?;
    connection.execute_batch(&artists_sql()).await?;
    connection.execute_batch(&artist_files_sql()).await?;
    Ok(())
}

/// An error unless this is a catalog of the current schema version.
pub async fn validate(connection: &Connection, db: &toasty::Db) -> Result<(), CatalogError> {
    for table in &db.schema().db.tables {
        let table = table.name.as_str();
        let mut rows = connection
            .query(
                "SELECT 1 FROM sqlite_schema WHERE type = 'table' AND name = ?1 LIMIT 1",
                [table],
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
    let version = match rows.next().await? {
        Some(row) => row.get::<String>(0)?,
        None => String::new(),
    };
    if version != CATALOG_SCHEMA_VERSION.to_string() {
        return Err(CatalogError::Schema(format!(
            "catalog schema version {version:?} is not supported by this build; expected {CATALOG_SCHEMA_VERSION}"
        )));
    }
    Ok(())
}
