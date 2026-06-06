use std::collections::BTreeMap;

use libsql::{Connection, params};
use serde_json::{Map, Number, Value};

use crate::CatalogError;

pub const CATALOG_SCHEMA_VERSION: i64 = 2;

pub async fn migrate(connection: &Connection) -> Result<(), CatalogError> {
    reject_legacy_store_schema(connection).await?;

    connection
        .execute_batch(
            r#"
            CREATE TABLE IF NOT EXISTS schema_meta (
                key TEXT PRIMARY KEY,
                value TEXT NOT NULL
            );

            INSERT OR IGNORE INTO schema_meta (key, value)
            VALUES ('catalog_schema_version', '0');

            CREATE TABLE IF NOT EXISTS library_info (
                id INTEGER PRIMARY KEY CHECK (id = 1),
                library_id TEXT NOT NULL,
                library_name TEXT NOT NULL,
                main_node_id TEXT NOT NULL,
                created_at_ms INTEGER NOT NULL,
                updated_at_ms INTEGER NOT NULL
            );

            CREATE TABLE IF NOT EXISTS local_device (
                id INTEGER PRIMARY KEY CHECK (id = 1),
                device_id TEXT NOT NULL,
                node_id TEXT NOT NULL,
                device_name TEXT NOT NULL,
                created_at_ms INTEGER NOT NULL,
                updated_at_ms INTEGER NOT NULL
            );

            CREATE TABLE IF NOT EXISTS devices (
                device_id TEXT PRIMARY KEY,
                node_id TEXT NOT NULL UNIQUE,
                display_name TEXT NOT NULL,
                added_at_ms INTEGER NOT NULL,
                updated_at_ms INTEGER NOT NULL
            );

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

            CREATE TABLE IF NOT EXISTS operations (
                device_id TEXT NOT NULL,
                sequence INTEGER NOT NULL,
                timestamp_ms INTEGER NOT NULL DEFAULT 0,
                payload TEXT NOT NULL,
                PRIMARY KEY (device_id, sequence)
            );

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

            CREATE TABLE IF NOT EXISTS tags (
                id TEXT PRIMARY KEY,
                name TEXT NOT NULL,
                sort_by TEXT NOT NULL DEFAULT 'track',
                last_used INTEGER NOT NULL DEFAULT 0,
                created_at_ms INTEGER NOT NULL,
                updated_at_ms INTEGER NOT NULL
            );

            CREATE TABLE IF NOT EXISTS track_tags (
                track_id TEXT NOT NULL,
                tag_id TEXT NOT NULL,
                created_at_ms INTEGER NOT NULL,
                PRIMARY KEY (track_id, tag_id),
                FOREIGN KEY (track_id) REFERENCES tracks(id) ON DELETE CASCADE,
                FOREIGN KEY (tag_id) REFERENCES tags(id) ON DELETE CASCADE
            );

            CREATE TABLE IF NOT EXISTS albums (
                id TEXT PRIMARY KEY,
                title TEXT NOT NULL,
                artist_id TEXT,
                year INTEGER,
                cover_art_blob_id TEXT,
                created_at_ms INTEGER NOT NULL,
                updated_at_ms INTEGER NOT NULL
            );

            CREATE TABLE IF NOT EXISTS artists (
                id TEXT PRIMARY KEY,
                name TEXT NOT NULL,
                sort_name TEXT NOT NULL,
                created_at_ms INTEGER NOT NULL,
                updated_at_ms INTEGER NOT NULL
            );

            CREATE TABLE IF NOT EXISTS blob_cache (
                blob_id TEXT PRIMARY KEY,
                status TEXT NOT NULL,
                local_path TEXT,
                size_bytes INTEGER,
                updated_at_ms INTEGER NOT NULL
            );

            CREATE TABLE IF NOT EXISTS blob_metadata (
                blob_id TEXT PRIMARY KEY,
                size_bytes INTEGER NOT NULL
            );

            INSERT OR IGNORE INTO blob_metadata (blob_id, size_bytes)
            SELECT blob_id, size_bytes
            FROM blob_cache
            WHERE size_bytes IS NOT NULL;

            CREATE TABLE IF NOT EXISTS replication_state (
                peer_node_id TEXT PRIMARY KEY,
                payload TEXT NOT NULL
            );

            CREATE INDEX IF NOT EXISTS idx_devices_node ON devices(node_id);
            CREATE INDEX IF NOT EXISTS idx_known_peers_device ON known_peers(device_id);
            CREATE INDEX IF NOT EXISTS idx_track_tags_tag_track ON track_tags(tag_id, track_id);
            CREATE INDEX IF NOT EXISTS idx_tracks_album ON tracks(album_id);
            CREATE INDEX IF NOT EXISTS idx_tracks_artist ON tracks(artist_id);
            CREATE INDEX IF NOT EXISTS idx_tracks_artist_album ON tracks(artist_id, album_id);
            CREATE INDEX IF NOT EXISTS idx_tracks_title ON tracks(title);
            CREATE INDEX IF NOT EXISTS idx_albums_artist_year ON albums(artist_id, year);
            CREATE INDEX IF NOT EXISTS idx_artists_sort_name ON artists(sort_name);
            CREATE INDEX IF NOT EXISTS idx_operations_timestamp ON operations(timestamp_ms);
            "#,
        )
        .await?;

    migrate_operation_blob_sizes(connection).await?;

    connection
        .execute(
            "UPDATE schema_meta SET value = ?1 WHERE key = 'catalog_schema_version'",
            [CATALOG_SCHEMA_VERSION],
        )
        .await?;

    Ok(())
}

async fn migrate_operation_blob_sizes(connection: &Connection) -> Result<(), CatalogError> {
    let mut sizes = BTreeMap::<String, u64>::new();
    let mut metadata_rows = connection
        .query("SELECT blob_id, size_bytes FROM blob_metadata", ())
        .await?;
    while let Some(row) = metadata_rows.next().await? {
        let blob_id: String = row.get(0)?;
        let size_bytes: i64 = row.get(1)?;
        let size_bytes = u64::try_from(size_bytes).map_err(|_| {
            CatalogError::Migration(format!(
                "blob {blob_id} has an invalid negative size in catalog metadata"
            ))
        })?;
        sizes.insert(blob_id, size_bytes);
    }

    let mut operation_rows = connection
        .query(
            "SELECT device_id, sequence, payload FROM operations ORDER BY device_id, sequence",
            (),
        )
        .await?;
    let mut operations = Vec::new();
    while let Some(row) = operation_rows.next().await? {
        operations.push((
            row.get::<String>(0)?,
            row.get::<i64>(1)?,
            row.get::<String>(2)?,
        ));
    }

    for (device_id, sequence, payload) in operations {
        let mut value: Value = serde_json::from_str(&payload).map_err(|error| {
            CatalogError::Migration(format!(
                "operation {device_id}:{sequence} contains invalid JSON: {error}"
            ))
        })?;
        let Some(kind) = value.get_mut("kind").and_then(Value::as_object_mut) else {
            continue;
        };
        let mut changed = false;

        if let Some(fields) = kind
            .get_mut("RegisterTrack")
            .and_then(Value::as_object_mut)
            .and_then(|register| register.get_mut("track"))
            .and_then(Value::as_object_mut)
        {
            changed |= backfill_operation_size(
                fields,
                "blob_id",
                "blob_size_bytes",
                &sizes,
                &device_id,
                sequence,
            )?;
        }

        if let Some(fields) = kind.get_mut("SetCoverArt").and_then(Value::as_object_mut) {
            changed |= backfill_operation_size(
                fields,
                "blob_id",
                "size_bytes",
                &sizes,
                &device_id,
                sequence,
            )?;
        }

        if changed {
            let payload = serde_json::to_string(&value)?;
            connection
                .execute(
                    "UPDATE operations SET payload = ?3 WHERE device_id = ?1 AND sequence = ?2",
                    params![device_id, sequence, payload],
                )
                .await?;
        }
    }

    Ok(())
}

fn backfill_operation_size(
    fields: &mut Map<String, Value>,
    blob_id_field: &str,
    size_field: &str,
    sizes: &BTreeMap<String, u64>,
    device_id: &str,
    sequence: i64,
) -> Result<bool, CatalogError> {
    if fields.contains_key(size_field) {
        return Ok(false);
    }

    let blob_id = fields
        .get(blob_id_field)
        .and_then(Value::as_str)
        .ok_or_else(|| {
            CatalogError::Migration(format!(
                "operation {device_id}:{sequence} is missing {blob_id_field}"
            ))
        })?;
    let size_bytes = sizes.get(blob_id).copied().ok_or_else(|| {
        CatalogError::Migration(format!(
            "operation {device_id}:{sequence} references blob {blob_id}, but its exact size is unavailable; re-import or re-pair this library"
        ))
    })?;
    fields.insert(
        size_field.to_owned(),
        Value::Number(Number::from(size_bytes)),
    );
    Ok(true)
}

async fn reject_legacy_store_schema(connection: &Connection) -> Result<(), CatalogError> {
    if table_exists(connection, "catalog_state").await? {
        return Err(CatalogError::Migration(
            "This database uses Tape's previous catalog format and cannot be opened by this build. Start with a new --db path or re-import the library into a fresh catalog.".to_owned(),
        ));
    }

    if table_exists(connection, "operations").await?
        && !table_has_column(connection, "operations", "timestamp_ms").await?
    {
        return Err(CatalogError::Migration(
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
