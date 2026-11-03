//! Applying an operation to the tables: the rules of docs/operations.md,
//! one function per kind. `tape-catalog-model` implements the same rules in
//! memory; `tests/model.rs` checks that both always agree.
//!
//! Operations reach here causally ready (checked by the caller), so every
//! track or tag they target was registered before; a missing row means it
//! was deleted, and the operation changes nothing.

use libsql::{Connection, params};
use tape_core::ops::{
    BlobId, NewTrack, OpId, Operation, OperationKind, TagId, TrackField, TrackId, TrackValue,
    Version,
};

use crate::CatalogError;
use crate::derived;
use crate::log::{self, device_to_sql};

/// A version as stored: timestamp then device, big-endian, so that byte
/// order is version order.
pub(crate) fn version_bytes(version: Version) -> Vec<u8> {
    let mut bytes = Vec::with_capacity(16);
    bytes.extend_from_slice(&version.timestamp.0.to_be_bytes());
    bytes.extend_from_slice(&version.device.0.to_be_bytes());
    bytes
}

pub(crate) fn track_key(track: TrackId) -> String {
    track.0.to_text()
}

pub(crate) fn tag_key(tag: TagId) -> String {
    tag.0.to_text()
}

pub(crate) fn blob_key(blob: BlobId) -> String {
    blob.to_text()
}

pub(crate) async fn apply(
    connection: &Connection,
    operation: &Operation,
) -> Result<(), CatalogError> {
    let version = version_bytes(operation.version());
    match &operation.kind {
        OperationKind::Observed { .. } => Ok(()),
        OperationKind::RegisterTrack(track) => {
            register_track(connection, operation, track, &version).await
        }
        OperationKind::SetTrackField { track, value } => {
            set_field(connection, *track, value, &version).await
        }
        OperationKind::ClearTrackField { track, field } => {
            clear_field(connection, *track, *field, &version).await
        }
        OperationKind::DeleteTrack { track } => delete_track(connection, *track).await,
        OperationKind::RecordListen { track, count } => {
            connection
                .execute(
                    "UPDATE tracks SET listen_count = listen_count + ?1 WHERE id = ?2",
                    params![i64::from(*count), track_key(*track)],
                )
                .await?;
            Ok(())
        }
        OperationKind::RecordListeningTime { track, seconds } => {
            connection
                .execute(
                    "UPDATE tracks SET listening_seconds = listening_seconds + ?1 WHERE id = ?2",
                    params![i64::from(*seconds), track_key(*track)],
                )
                .await?;
            Ok(())
        }
        OperationKind::RegisterTag { name } => {
            connection
                .execute(
                    r#"INSERT INTO tags (id, name, name_v, display_name, last_used)
                       VALUES (?1, ?2, ?3, ?2, COALESCE((SELECT MAX(last_used) FROM tags), 0) + 1)"#,
                    params![tag_key(TagId(operation.id)), name.as_str(), version],
                )
                .await?;
            derived::refresh_display_names(connection, name).await
        }
        OperationKind::RenameTag { tag, name } => {
            rename_tag(connection, *tag, name, &version).await
        }
        OperationKind::DeleteTag { tag } => delete_tag(connection, *tag).await,
        OperationKind::AddTagToTrack { track, tag } => {
            add_tag(connection, operation.id, *track, *tag).await
        }
        OperationKind::RemoveTagFromTrack { track, tag } => {
            remove_tag(connection, operation, *track, *tag).await
        }
        OperationKind::AddDevice { key, name } => {
            connection
                .execute(
                    r#"INSERT INTO devices (id, key, name, name_v)
                       SELECT ?1, ?2, ?3, ?4
                       WHERE NOT EXISTS (SELECT 1 FROM removed_devices WHERE id = ?1)
                       ON CONFLICT (id) DO UPDATE SET name = excluded.name, name_v = excluded.name_v
                       WHERE excluded.name_v > devices.name_v"#,
                    params![
                        device_to_sql(key.device_id()),
                        key.0.to_vec(),
                        name.as_str(),
                        version
                    ],
                )
                .await?;
            Ok(())
        }
        OperationKind::RenameDevice { device, name } => {
            connection
                .execute(
                    "UPDATE devices SET name = ?1, name_v = ?2 WHERE id = ?3 AND name_v < ?2",
                    params![name.as_str(), version, device_to_sql(*device)],
                )
                .await?;
            Ok(())
        }
        OperationKind::RemoveDevice { device } => {
            let id = device_to_sql(*device);
            connection
                .execute(
                    "INSERT OR IGNORE INTO removed_devices (id) VALUES (?1)",
                    [id],
                )
                .await?;
            connection
                .execute("DELETE FROM devices WHERE id = ?1", [id])
                .await?;
            Ok(())
        }
        OperationKind::SetDiscoverySecret { secret } => {
            connection
                .execute(
                    r#"INSERT INTO discovery_secret (id, secret, secret_v) VALUES (1, ?1, ?2)
                       ON CONFLICT (id) DO UPDATE SET secret = excluded.secret, secret_v = excluded.secret_v
                       WHERE excluded.secret_v > discovery_secret.secret_v"#,
                    params![secret.0.to_vec(), version],
                )
                .await?;
            Ok(())
        }
    }
}

async fn register_track(
    connection: &Connection,
    operation: &Operation,
    track: &NewTrack,
    version: &[u8],
) -> Result<(), CatalogError> {
    let id = TrackId(operation.id);
    // "Added at" is the registration's timestamp, so a rebuild gives the
    // same value.
    let added_at_ms = operation.timestamp.0 as i64;
    connection
        .execute(
            r#"INSERT INTO tracks (
                   id, blob_id, size, duration_seconds,
                   title, title_v, artist, artist_v, album, album_v, album_artist, album_artist_v,
                   track_number, track_number_v, disc_number, disc_number_v, year, year_v,
                   cover_blob_id, cover_size, cover_v, artist_id, album_id, created_at_ms)
               VALUES (?1, ?2, ?3, ?4, ?5, ?11, ?6, ?11, ?7, ?11, ?8, ?11, ?9, ?11, ?10, ?11, ?12, ?11,
                       NULL, NULL, ?11, '', NULL, ?13)"#,
            params![
                track_key(id),
                blob_key(track.blob),
                track.size as i64,
                track.duration_seconds.map(i64::from),
                track.title.as_str(),
                track.artist.as_str(),
                track.album.as_deref(),
                track.album_artist.as_deref(),
                track.track_number.map(i64::from),
                track.disc_number.map(i64::from),
                version.to_vec(),
                track.year.map(i64::from),
                added_at_ms,
            ],
        )
        .await?;
    derived::refresh_track(connection, id, None).await
}

/// The columns a field is stored in, and its version column.
fn field_columns(field: TrackField) -> (&'static [&'static str], &'static str) {
    match field {
        TrackField::Title => (&["title"], "title_v"),
        TrackField::Artist => (&["artist"], "artist_v"),
        TrackField::Album => (&["album"], "album_v"),
        TrackField::AlbumArtist => (&["album_artist"], "album_artist_v"),
        TrackField::TrackNumber => (&["track_number"], "track_number_v"),
        TrackField::DiscNumber => (&["disc_number"], "disc_number_v"),
        TrackField::Year => (&["year"], "year_v"),
        TrackField::Cover => (&["cover_blob_id", "cover_size"], "cover_v"),
    }
}

async fn set_field(
    connection: &Connection,
    track: TrackId,
    value: &TrackValue,
    version: &[u8],
) -> Result<(), CatalogError> {
    let values = match value {
        TrackValue::Title(text)
        | TrackValue::Artist(text)
        | TrackValue::Album(text)
        | TrackValue::AlbumArtist(text) => vec![libsql::Value::Text(text.clone())],
        TrackValue::TrackNumber(number)
        | TrackValue::DiscNumber(number)
        | TrackValue::Year(number) => vec![libsql::Value::Integer(i64::from(*number))],
        TrackValue::Cover { blob, size } => vec![
            libsql::Value::Text(blob_key(*blob)),
            libsql::Value::Integer(*size as i64),
        ],
    };
    write_field(connection, track, value.field(), values, version).await
}

async fn clear_field(
    connection: &Connection,
    track: TrackId,
    field: TrackField,
    version: &[u8],
) -> Result<(), CatalogError> {
    if !field.is_clearable() {
        return Ok(());
    }
    let (columns, _) = field_columns(field);
    let nulls = vec![libsql::Value::Null; columns.len()];
    write_field(connection, track, field, nulls, version).await
}

/// Last writer wins: the new values are written only if `version` is
/// higher than the field's.
async fn write_field(
    connection: &Connection,
    track: TrackId,
    field: TrackField,
    values: Vec<libsql::Value>,
    version: &[u8],
) -> Result<(), CatalogError> {
    let (columns, version_column) = field_columns(field);
    debug_assert_eq!(columns.len(), values.len());
    let before = derived::grouping(connection, track).await?;
    let assignments: String = columns
        .iter()
        .enumerate()
        .map(|(i, column)| format!("{column} = ?{}, ", i + 3))
        .collect();
    let sql = format!(
        "UPDATE tracks SET {assignments}{version_column} = ?1 WHERE id = ?2 AND {version_column} < ?1"
    );
    let mut parameters = vec![
        libsql::Value::Blob(version.to_vec()),
        libsql::Value::Text(track_key(track)),
    ];
    parameters.extend(values);
    connection
        .execute(&sql, libsql::params_from_iter(parameters))
        .await?;
    derived::refresh_track(connection, track, before).await
}

async fn delete_track(connection: &Connection, track: TrackId) -> Result<(), CatalogError> {
    let key = track_key(track);
    let before = derived::grouping(connection, track).await?;
    connection
        .execute(
            "INSERT OR IGNORE INTO deleted_tracks (id) VALUES (?1)",
            [key.as_str()],
        )
        .await?;
    connection
        .execute(
            "DELETE FROM track_tag_adds WHERE track_id = ?1",
            [key.as_str()],
        )
        .await?;
    connection
        .execute("DELETE FROM tracks WHERE id = ?1", [key.as_str()])
        .await?;
    if let Some(before) = before {
        derived::refresh_groups(connection, &[before]).await?;
    }
    Ok(())
}

async fn rename_tag(
    connection: &Connection,
    tag: TagId,
    name: &str,
    version: &[u8],
) -> Result<(), CatalogError> {
    let key = tag_key(tag);
    let mut rows = connection
        .query("SELECT name FROM tags WHERE id = ?1", [key.as_str()])
        .await?;
    let Some(row) = rows.next().await? else {
        return Ok(()); // deleted
    };
    let old_name: String = row.get(0)?;
    drop(rows);
    connection
        .execute(
            "UPDATE tags SET name = ?1, name_v = ?2 WHERE id = ?3 AND name_v < ?2",
            params![name, version.to_vec(), key.as_str()],
        )
        .await?;
    derived::refresh_display_names(connection, &old_name).await?;
    derived::refresh_display_names(connection, name).await
}

async fn delete_tag(connection: &Connection, tag: TagId) -> Result<(), CatalogError> {
    let key = tag_key(tag);
    let mut rows = connection
        .query("SELECT name FROM tags WHERE id = ?1", [key.as_str()])
        .await?;
    let name: Option<String> = match rows.next().await? {
        Some(row) => Some(row.get(0)?),
        None => None,
    };
    drop(rows);
    connection
        .execute(
            "INSERT OR IGNORE INTO deleted_tags (id) VALUES (?1)",
            [key.as_str()],
        )
        .await?;
    connection
        .execute(
            "DELETE FROM track_tag_adds WHERE tag_id = ?1",
            [key.as_str()],
        )
        .await?;
    connection
        .execute("DELETE FROM tags WHERE id = ?1", [key.as_str()])
        .await?;
    if let Some(name) = name {
        derived::refresh_display_names(connection, &name).await?;
    }
    Ok(())
}

async fn add_tag(
    connection: &Connection,
    id: OpId,
    track: TrackId,
    tag: TagId,
) -> Result<(), CatalogError> {
    // Only for a live track and a live tag: a deleted one has no row.
    connection
        .execute(
            r#"INSERT INTO track_tag_adds (track_id, tag_id, device, last_add)
               SELECT ?1, ?2, ?3, ?4
               WHERE EXISTS (SELECT 1 FROM tracks WHERE id = ?1)
                 AND EXISTS (SELECT 1 FROM tags WHERE id = ?2)
               ON CONFLICT (track_id, tag_id, device) DO UPDATE SET last_add = MAX(last_add, excluded.last_add)"#,
            params![track_key(track), tag_key(tag), device_to_sql(id.device), i64::from(id.sequence)],
        )
        .await?;
    // Local ordering preference: recently used tags first.
    connection
        .execute(
            "UPDATE tags SET last_used = (SELECT MAX(last_used) FROM tags) + 1 WHERE id = ?1",
            [tag_key(tag)],
        )
        .await?;
    Ok(())
}

async fn remove_tag(
    connection: &Connection,
    operation: &Operation,
    track: TrackId,
    tag: TagId,
) -> Result<(), CatalogError> {
    // Cancel each device's latest addition if the remover had seen it.
    let basis = log::basis(connection, operation).await?;
    let mut rows = connection
        .query(
            "SELECT device, last_add FROM track_tag_adds WHERE track_id = ?1 AND tag_id = ?2",
            params![track_key(track), tag_key(tag)],
        )
        .await?;
    let mut seen = Vec::new();
    while let Some(row) = rows.next().await? {
        let device = log::device_from_sql(row.get(0)?);
        let last_add: i64 = row.get(1)?;
        if basis.contains(OpId::new(device, last_add as u32)) {
            seen.push(device);
        }
    }
    drop(rows);
    for device in seen {
        connection
            .execute(
                "DELETE FROM track_tag_adds WHERE track_id = ?1 AND tag_id = ?2 AND device = ?3",
                params![track_key(track), tag_key(tag), device_to_sql(device)],
            )
            .await?;
    }
    Ok(())
}
