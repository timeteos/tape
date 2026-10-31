use libsql::Connection;

use crate::CatalogError;

// SQLite row structs mirror stored column shapes. Domain types are applied by
// catalog and read-model code at the application boundary.

pub const CATALOG_SCHEMA_VERSION: i64 = 2;

pub async fn initialize(connection: &Connection) -> Result<(), CatalogError> {
    let sql = initialization_sql();
    connection.execute_batch(sql.as_str()).await?;
    write_schema_version(connection).await
}

pub async fn validate(connection: &Connection) -> Result<(), CatalogError> {
    reject_legacy_store_schema(connection).await?;

    for table in TABLES {
        if !table_exists(connection, table).await? {
            return Err(CatalogError::Database(format!(
                "catalog database is missing required table {table}"
            )));
        }
    }

    let version = read_schema_version(connection).await?;
    if version != CATALOG_SCHEMA_VERSION {
        return Err(CatalogError::Schema(format!(
            "catalog schema version {version} is not supported by this build; expected {CATALOG_SCHEMA_VERSION}"
        )));
    }

    Ok(())
}

pub fn initialization_sql() -> String {
    let mut statements = vec![
        schema_meta::CREATE_TABLE_SQL,
        schema_meta::INSERT_DEFAULT_VERSION_SQL,
        library_info::CREATE_TABLE_SQL,
        local_device::CREATE_TABLE_SQL,
        devices::CREATE_TABLE_SQL,
        known_peers::CREATE_TABLE_SQL,
        operations::CREATE_TABLE_SQL,
        tracks::CREATE_TABLE_SQL,
        tags::CREATE_TABLE_SQL,
        track_tags::CREATE_TABLE_SQL,
        albums::CREATE_TABLE_SQL,
        artists::CREATE_TABLE_SQL,
        blob_cache::CREATE_TABLE_SQL,
        blob_metadata::CREATE_TABLE_SQL,
        blob_metadata::BACKFILL_FROM_BLOB_CACHE_SQL,
        replication_state::CREATE_TABLE_SQL,
    ];
    statements.extend(indexes::CREATE_SQL);
    statements.join("\n\n")
}

async fn write_schema_version(connection: &Connection) -> Result<(), CatalogError> {
    connection
        .execute(
            "UPDATE schema_meta SET value = ?1 WHERE key = 'catalog_schema_version'",
            [CATALOG_SCHEMA_VERSION],
        )
        .await?;
    Ok(())
}

async fn read_schema_version(connection: &Connection) -> Result<i64, CatalogError> {
    let mut rows = connection
        .query(
            "SELECT value FROM schema_meta WHERE key = 'catalog_schema_version' LIMIT 1",
            (),
        )
        .await?;
    let Some(row) = rows.next().await? else {
        return Err(CatalogError::Database(
            "catalog database is missing catalog_schema_version".to_owned(),
        ));
    };

    let value: String = row.get(0)?;
    value.parse::<i64>().map_err(|error| {
        CatalogError::Database(format!(
            "catalog_schema_version contains invalid value {value:?}: {error}"
        ))
    })
}

async fn reject_legacy_store_schema(connection: &Connection) -> Result<(), CatalogError> {
    if table_exists(connection, "catalog_state").await? {
        return Err(CatalogError::Schema(
            "This database uses Tape's previous catalog format and cannot be opened by this build. Start with a new --db path or re-import the library into a fresh catalog.".to_owned(),
        ));
    }

    if table_exists(connection, "operations").await?
        && !table_has_column(connection, "operations", "timestamp_ms").await?
    {
        return Err(CatalogError::Schema(
            "This database has an older operation log schema and cannot be opened by this build. Start with a new --db path or re-import the library into a fresh catalog.".to_owned(),
        ));
    }

    Ok(())
}

async fn table_exists(connection: &Connection, table: &str) -> Result<bool, CatalogError> {
    let mut rows = connection
        .query(
            "SELECT 1 FROM sqlite_schema WHERE type = 'table' AND name = ?1 LIMIT 1",
            [table],
        )
        .await?;
    Ok(rows.next().await?.is_some())
}

async fn table_has_column(
    connection: &Connection,
    table: &str,
    column: &str,
) -> Result<bool, CatalogError> {
    let mut rows = connection
        .query(&format!("PRAGMA table_info({table})"), ())
        .await?;
    while let Some(row) = rows.next().await? {
        let name: String = row.get(1)?;
        if name == column {
            return Ok(true);
        }
    }
    Ok(false)
}

pub const TABLES: &[&str] = &[
    schema_meta::TABLE,
    library_info::TABLE,
    local_device::TABLE,
    devices::TABLE,
    known_peers::TABLE,
    operations::TABLE,
    tracks::TABLE,
    tags::TABLE,
    track_tags::TABLE,
    albums::TABLE,
    artists::TABLE,
    blob_cache::TABLE,
    blob_metadata::TABLE,
    replication_state::TABLE,
];

pub mod schema_meta {
    pub const TABLE: &str = "schema_meta";

    pub mod col {
        pub const KEY: &str = "key";
        pub const VALUE: &str = "value";
    }

    #[derive(Debug, Clone, PartialEq, Eq)]
    pub struct Row {
        pub key: String,
        pub value: String,
    }

    pub const CREATE_TABLE_SQL: &str = r#"
            CREATE TABLE IF NOT EXISTS schema_meta (
                key TEXT PRIMARY KEY,
                value TEXT NOT NULL
            );
            "#;

    pub const INSERT_DEFAULT_VERSION_SQL: &str = r#"
            INSERT OR IGNORE INTO schema_meta (key, value)
            VALUES ('catalog_schema_version', '0');
            "#;
}

pub mod library_info {
    pub const TABLE: &str = "library_info";

    pub mod col {
        pub const ID: &str = "id";
        pub const LIBRARY_ID: &str = "library_id";
        pub const LIBRARY_NAME: &str = "library_name";
        pub const MAIN_NODE_ID: &str = "main_node_id";
        pub const CREATED_AT_MS: &str = "created_at_ms";
        pub const UPDATED_AT_MS: &str = "updated_at_ms";
    }

    #[derive(Debug, Clone, PartialEq, Eq)]
    pub struct Row {
        pub id: i64,
        pub library_id: String,
        pub library_name: String,
        pub main_node_id: String,
        pub created_at_ms: i64,
        pub updated_at_ms: i64,
    }

    pub const CREATE_TABLE_SQL: &str = r#"
            CREATE TABLE IF NOT EXISTS library_info (
                id INTEGER PRIMARY KEY CHECK (id = 1),
                library_id TEXT NOT NULL,
                library_name TEXT NOT NULL,
                main_node_id TEXT NOT NULL,
                created_at_ms INTEGER NOT NULL,
                updated_at_ms INTEGER NOT NULL
            );
            "#;
}

pub mod local_device {
    pub const TABLE: &str = "local_device";

    pub mod col {
        pub const ID: &str = "id";
        pub const DEVICE_ID: &str = "device_id";
        pub const NODE_ID: &str = "node_id";
        pub const DEVICE_NAME: &str = "device_name";
        pub const CREATED_AT_MS: &str = "created_at_ms";
        pub const UPDATED_AT_MS: &str = "updated_at_ms";
    }

    #[derive(Debug, Clone, PartialEq, Eq)]
    pub struct Row {
        pub id: i64,
        pub device_id: String,
        pub node_id: String,
        pub device_name: String,
        pub created_at_ms: i64,
        pub updated_at_ms: i64,
    }

    pub const CREATE_TABLE_SQL: &str = r#"
            CREATE TABLE IF NOT EXISTS local_device (
                id INTEGER PRIMARY KEY CHECK (id = 1),
                device_id TEXT NOT NULL,
                node_id TEXT NOT NULL,
                device_name TEXT NOT NULL,
                created_at_ms INTEGER NOT NULL,
                updated_at_ms INTEGER NOT NULL
            );
            "#;
}

pub mod devices {
    pub const TABLE: &str = "devices";

    pub mod col {
        pub const DEVICE_ID: &str = "device_id";
        pub const NODE_ID: &str = "node_id";
        pub const DISPLAY_NAME: &str = "display_name";
        pub const ADDED_AT_MS: &str = "added_at_ms";
        pub const UPDATED_AT_MS: &str = "updated_at_ms";
    }

    #[derive(Debug, Clone, PartialEq, Eq)]
    pub struct Row {
        pub device_id: String,
        pub node_id: String,
        pub display_name: String,
        pub added_at_ms: i64,
        pub updated_at_ms: i64,
    }

    pub const CREATE_TABLE_SQL: &str = r#"
            CREATE TABLE IF NOT EXISTS devices (
                device_id TEXT PRIMARY KEY,
                node_id TEXT NOT NULL UNIQUE,
                display_name TEXT NOT NULL,
                added_at_ms INTEGER NOT NULL,
                updated_at_ms INTEGER NOT NULL
            );
            "#;
}

pub mod known_peers {
    pub const TABLE: &str = "known_peers";

    pub mod col {
        pub const NODE_ID: &str = "node_id";
        pub const DEVICE_ID: &str = "device_id";
        pub const LAST_DEVICE_NAME: &str = "last_device_name";
        pub const LAST_REPLICATION_ADDRESS: &str = "last_replication_address";
        pub const LAST_PAIRING_ADDRESS: &str = "last_pairing_address";
        pub const LAST_SEEN_AT_MS: &str = "last_seen_at_ms";
        pub const LAST_REACHABLE_AT_MS: &str = "last_reachable_at_ms";
        pub const LAST_ERROR: &str = "last_error";
    }

    #[derive(Debug, Clone, PartialEq, Eq)]
    pub struct Row {
        pub node_id: String,
        pub device_id: String,
        pub last_device_name: String,
        pub last_replication_address: Option<String>,
        pub last_pairing_address: Option<String>,
        pub last_seen_at_ms: Option<i64>,
        pub last_reachable_at_ms: Option<i64>,
        pub last_error: Option<String>,
    }

    pub const CREATE_TABLE_SQL: &str = r#"
            CREATE TABLE IF NOT EXISTS known_peers (
                node_id TEXT PRIMARY KEY,
                device_id TEXT NOT NULL,
                last_device_name TEXT NOT NULL,
                last_replication_address TEXT,
                last_pairing_address TEXT,
                last_seen_at_ms INTEGER,
                last_reachable_at_ms INTEGER,
                last_error TEXT
            );
            "#;
}

pub mod operations {
    pub const TABLE: &str = "operations";

    pub mod col {
        pub const DEVICE_ID: &str = "device_id";
        pub const SEQUENCE: &str = "sequence";
        pub const TIMESTAMP_MS: &str = "timestamp_ms";
        pub const PAYLOAD: &str = "payload";
    }

    #[derive(Debug, Clone, PartialEq, Eq)]
    pub struct Row {
        pub device_id: String,
        pub sequence: i64,
        pub timestamp_ms: i64,
        pub payload: String,
    }

    pub const CREATE_TABLE_SQL: &str = r#"
            CREATE TABLE IF NOT EXISTS operations (
                device_id TEXT NOT NULL,
                sequence INTEGER NOT NULL,
                timestamp_ms INTEGER NOT NULL DEFAULT 0,
                payload TEXT NOT NULL,
                PRIMARY KEY (device_id, sequence)
            );
            "#;
}

pub mod tracks {
    pub const TABLE: &str = "tracks";

    pub mod col {
        pub const ID: &str = "id";
        pub const BLOB_ID: &str = "blob_id";
        pub const FILE_PATH: &str = "file_path";
        pub const TITLE: &str = "title";
        pub const ARTIST_ID: &str = "artist_id";
        pub const ARTIST_NAME: &str = "artist_name";
        pub const ALBUM_ID: &str = "album_id";
        pub const ALBUM_TITLE: &str = "album_title";
        pub const TRACK_NUMBER: &str = "track_number";
        pub const DISC_NUMBER: &str = "disc_number";
        pub const DURATION_SECONDS: &str = "duration_seconds";
        pub const RELEASE_YEAR: &str = "release_year";
        pub const COVER_ART_BLOB_ID: &str = "cover_art_blob_id";
        pub const SOURCE_KIND: &str = "source_kind";
        pub const SOURCE_PAYLOAD: &str = "source_payload";
        pub const LISTEN_COUNT: &str = "listen_count";
        pub const LISTENING_SECONDS: &str = "listening_seconds";
        pub const CREATED_AT_MS: &str = "created_at_ms";
        pub const UPDATED_AT_MS: &str = "updated_at_ms";
    }

    #[derive(Debug, Clone, PartialEq, Eq)]
    pub struct Row {
        pub id: String,
        pub blob_id: Option<String>,
        pub file_path: Option<String>,
        pub title: String,
        pub artist_id: Option<String>,
        pub artist_name: String,
        pub album_id: Option<String>,
        pub album_title: Option<String>,
        pub track_number: Option<i64>,
        pub disc_number: Option<i64>,
        pub duration_seconds: Option<i64>,
        pub release_year: Option<i64>,
        pub cover_art_blob_id: Option<String>,
        pub source_kind: String,
        pub source_payload: Option<String>,
        pub listen_count: i64,
        pub listening_seconds: i64,
        pub created_at_ms: i64,
        pub updated_at_ms: i64,
    }

    pub const CREATE_TABLE_SQL: &str = r#"
            CREATE TABLE IF NOT EXISTS tracks (
                id TEXT PRIMARY KEY,
                blob_id TEXT,
                file_path TEXT,
                title TEXT NOT NULL,
                artist_id TEXT,
                artist_name TEXT NOT NULL DEFAULT '',
                album_id TEXT,
                album_title TEXT,
                track_number INTEGER,
                disc_number INTEGER,
                duration_seconds INTEGER,
                release_year INTEGER,
                cover_art_blob_id TEXT,
                source_kind TEXT NOT NULL,
                source_payload TEXT,
                listen_count INTEGER NOT NULL DEFAULT 0,
                listening_seconds INTEGER NOT NULL DEFAULT 0,
                created_at_ms INTEGER NOT NULL,
                updated_at_ms INTEGER NOT NULL
            );
            "#;
}

pub mod tags {
    pub const TABLE: &str = "tags";

    pub mod col {
        pub const ID: &str = "id";
        pub const NAME: &str = "name";
        pub const SORT_BY: &str = "sort_by";
        pub const LAST_USED: &str = "last_used";
        pub const CREATED_AT_MS: &str = "created_at_ms";
        pub const UPDATED_AT_MS: &str = "updated_at_ms";
    }

    #[derive(Debug, Clone, PartialEq, Eq)]
    pub struct Row {
        pub id: String,
        pub name: String,
        pub sort_by: String,
        pub last_used: i64,
        pub created_at_ms: i64,
        pub updated_at_ms: i64,
    }

    pub const CREATE_TABLE_SQL: &str = r#"
            CREATE TABLE IF NOT EXISTS tags (
                id TEXT PRIMARY KEY,
                name TEXT NOT NULL,
                sort_by TEXT NOT NULL DEFAULT 'track',
                last_used INTEGER NOT NULL DEFAULT 0,
                created_at_ms INTEGER NOT NULL,
                updated_at_ms INTEGER NOT NULL
            );
            "#;
}

pub mod track_tags {
    pub const TABLE: &str = "track_tags";

    pub mod col {
        pub const TRACK_ID: &str = "track_id";
        pub const TAG_ID: &str = "tag_id";
        pub const CREATED_AT_MS: &str = "created_at_ms";
    }

    #[derive(Debug, Clone, PartialEq, Eq)]
    pub struct Row {
        pub track_id: String,
        pub tag_id: String,
        pub created_at_ms: i64,
    }

    pub const CREATE_TABLE_SQL: &str = r#"
            CREATE TABLE IF NOT EXISTS track_tags (
                track_id TEXT NOT NULL,
                tag_id TEXT NOT NULL,
                created_at_ms INTEGER NOT NULL,
                PRIMARY KEY (track_id, tag_id),
                FOREIGN KEY (track_id) REFERENCES tracks(id) ON DELETE CASCADE,
                FOREIGN KEY (tag_id) REFERENCES tags(id) ON DELETE CASCADE
            );
            "#;
}

pub mod albums {
    pub const TABLE: &str = "albums";

    pub mod col {
        pub const ID: &str = "id";
        pub const TITLE: &str = "title";
        pub const ARTIST_ID: &str = "artist_id";
        pub const YEAR: &str = "year";
        pub const COVER_ART_BLOB_ID: &str = "cover_art_blob_id";
        pub const CREATED_AT_MS: &str = "created_at_ms";
        pub const UPDATED_AT_MS: &str = "updated_at_ms";
    }

    #[derive(Debug, Clone, PartialEq, Eq)]
    pub struct Row {
        pub id: String,
        pub title: String,
        pub artist_id: Option<String>,
        pub year: Option<i64>,
        pub cover_art_blob_id: Option<String>,
        pub created_at_ms: i64,
        pub updated_at_ms: i64,
    }

    pub const CREATE_TABLE_SQL: &str = r#"
            CREATE TABLE IF NOT EXISTS albums (
                id TEXT PRIMARY KEY,
                title TEXT NOT NULL,
                artist_id TEXT,
                year INTEGER,
                cover_art_blob_id TEXT,
                created_at_ms INTEGER NOT NULL,
                updated_at_ms INTEGER NOT NULL
            );
            "#;
}

pub mod artists {
    pub const TABLE: &str = "artists";

    pub mod col {
        pub const ID: &str = "id";
        pub const NAME: &str = "name";
        pub const SORT_NAME: &str = "sort_name";
        pub const CREATED_AT_MS: &str = "created_at_ms";
        pub const UPDATED_AT_MS: &str = "updated_at_ms";
    }

    #[derive(Debug, Clone, PartialEq, Eq)]
    pub struct Row {
        pub id: String,
        pub name: String,
        pub sort_name: String,
        pub created_at_ms: i64,
        pub updated_at_ms: i64,
    }

    pub const CREATE_TABLE_SQL: &str = r#"
            CREATE TABLE IF NOT EXISTS artists (
                id TEXT PRIMARY KEY,
                name TEXT NOT NULL,
                sort_name TEXT NOT NULL,
                created_at_ms INTEGER NOT NULL,
                updated_at_ms INTEGER NOT NULL
            );
            "#;
}

pub mod blob_cache {
    pub const TABLE: &str = "blob_cache";

    pub mod col {
        pub const BLOB_ID: &str = "blob_id";
        pub const STATUS: &str = "status";
        pub const LOCAL_PATH: &str = "local_path";
        pub const SIZE_BYTES: &str = "size_bytes";
        pub const UPDATED_AT_MS: &str = "updated_at_ms";
    }

    #[derive(Debug, Clone, PartialEq, Eq)]
    pub struct Row {
        pub blob_id: String,
        pub status: String,
        pub local_path: Option<String>,
        pub size_bytes: Option<i64>,
        pub updated_at_ms: i64,
    }

    pub const CREATE_TABLE_SQL: &str = r#"
            CREATE TABLE IF NOT EXISTS blob_cache (
                blob_id TEXT PRIMARY KEY,
                status TEXT NOT NULL,
                local_path TEXT,
                size_bytes INTEGER,
                updated_at_ms INTEGER NOT NULL
            );
            "#;
}

pub mod blob_metadata {
    pub const TABLE: &str = "blob_metadata";

    pub mod col {
        pub const BLOB_ID: &str = "blob_id";
        pub const SIZE_BYTES: &str = "size_bytes";
    }

    #[derive(Debug, Clone, PartialEq, Eq)]
    pub struct Row {
        pub blob_id: String,
        pub size_bytes: i64,
    }

    pub const CREATE_TABLE_SQL: &str = r#"
            CREATE TABLE IF NOT EXISTS blob_metadata (
                blob_id TEXT PRIMARY KEY,
                size_bytes INTEGER NOT NULL
            );
            "#;

    pub const BACKFILL_FROM_BLOB_CACHE_SQL: &str = r#"
            INSERT OR IGNORE INTO blob_metadata (blob_id, size_bytes)
            SELECT blob_id, size_bytes
            FROM blob_cache
            WHERE size_bytes IS NOT NULL;
            "#;
}

pub mod replication_state {
    pub const TABLE: &str = "replication_state";

    pub mod col {
        pub const PEER_NODE_ID: &str = "peer_node_id";
        pub const PAYLOAD: &str = "payload";
    }

    #[derive(Debug, Clone, PartialEq, Eq)]
    pub struct Row {
        pub peer_node_id: String,
        pub payload: String,
    }

    pub const CREATE_TABLE_SQL: &str = r#"
            CREATE TABLE IF NOT EXISTS replication_state (
                peer_node_id TEXT PRIMARY KEY,
                payload TEXT NOT NULL
            );
            "#;
}

pub mod indexes {
    pub const IDX_DEVICES_NODE: &str = "idx_devices_node";
    pub const IDX_KNOWN_PEERS_DEVICE: &str = "idx_known_peers_device";
    pub const IDX_TRACK_TAGS_TAG_TRACK: &str = "idx_track_tags_tag_track";
    pub const IDX_TRACKS_ALBUM: &str = "idx_tracks_album";
    pub const IDX_TRACKS_ARTIST: &str = "idx_tracks_artist";
    pub const IDX_TRACKS_ARTIST_ALBUM: &str = "idx_tracks_artist_album";
    pub const IDX_TRACKS_TITLE: &str = "idx_tracks_title";
    pub const IDX_ALBUMS_ARTIST_YEAR: &str = "idx_albums_artist_year";
    pub const IDX_ARTISTS_SORT_NAME: &str = "idx_artists_sort_name";
    pub const IDX_OPERATIONS_TIMESTAMP: &str = "idx_operations_timestamp";

    pub const CREATE_SQL: &[&str] = &[
        "CREATE INDEX IF NOT EXISTS idx_devices_node ON devices(node_id);",
        "CREATE INDEX IF NOT EXISTS idx_known_peers_device ON known_peers(device_id);",
        "CREATE INDEX IF NOT EXISTS idx_track_tags_tag_track ON track_tags(tag_id, track_id);",
        "CREATE INDEX IF NOT EXISTS idx_tracks_album ON tracks(album_id);",
        "CREATE INDEX IF NOT EXISTS idx_tracks_artist ON tracks(artist_id);",
        "CREATE INDEX IF NOT EXISTS idx_tracks_artist_album ON tracks(artist_id, album_id);",
        "CREATE INDEX IF NOT EXISTS idx_tracks_title ON tracks(title);",
        "CREATE INDEX IF NOT EXISTS idx_albums_artist_year ON albums(artist_id, year);",
        "CREATE INDEX IF NOT EXISTS idx_artists_sort_name ON artists(sort_name);",
        "CREATE INDEX IF NOT EXISTS idx_operations_timestamp ON operations(timestamp_ms);",
    ];
}
