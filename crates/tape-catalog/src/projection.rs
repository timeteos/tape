use libsql::{Transaction, params};
use tape_core::{Operation, OperationKind, TrackRegistration, TrackSource};

use crate::CatalogError;
use crate::util::sort_key;

pub(crate) async fn apply_projection(
    tx: &Transaction,
    operation: &Operation,
    timestamp_ms: i64,
) -> Result<(), CatalogError> {
    match &operation.kind {
        OperationKind::RegisterTag { tag } => {
            tx.execute(
                r#"
                INSERT INTO tags (id, name, sort_by, last_used, created_at_ms, updated_at_ms)
                VALUES (
                    ?1,
                    ?2,
                    'track',
                    COALESCE((SELECT MAX(last_used) FROM tags), 0) + 1,
                    ?3,
                    ?3
                )
                ON CONFLICT(id) DO UPDATE SET name = excluded.name, updated_at_ms = excluded.updated_at_ms
                "#,
                params![tag.id.0.as_str(), tag.name.as_str(), timestamp_ms],
            )
            .await?;
        }
        OperationKind::RegisterTrack { track } => {
            upsert_blob_metadata(tx, &track.blob_id, track.blob_size_bytes).await?;
            upsert_artist_from_track(tx, track, timestamp_ms).await?;
            upsert_album_from_track(tx, track, timestamp_ms).await?;
            let (source_kind, source_payload) = source_to_row(&track.source)?;
            tx.execute(
                r#"
                INSERT INTO tracks (
                    id, blob_id, file_path, title, artist_id, artist_name, album_id, album_title,
                    track_number, disc_number, duration_seconds, release_year, cover_art_blob_id,
                    source_kind, source_payload, listen_count, listening_seconds, created_at_ms, updated_at_ms
                )
                VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, NULL, ?13, ?14, 0, 0, ?15, ?15)
                ON CONFLICT(id) DO UPDATE SET
                    blob_id = excluded.blob_id,
                    file_path = excluded.file_path,
                    title = excluded.title,
                    artist_id = excluded.artist_id,
                    artist_name = excluded.artist_name,
                    album_id = excluded.album_id,
                    album_title = excluded.album_title,
                    track_number = excluded.track_number,
                    disc_number = excluded.disc_number,
                    duration_seconds = excluded.duration_seconds,
                    release_year = excluded.release_year,
                    source_kind = excluded.source_kind,
                    source_payload = excluded.source_payload,
                    updated_at_ms = excluded.updated_at_ms
                "#,
                params![
                    track.track_id.0.as_str(),
                    track.blob_id.0.as_str(),
                    source_file_path(&track.source),
                    track.title.as_str(),
                    track.artist_id.0.as_str(),
                    track.artist_name.as_str(),
                    track.album_id.as_ref().map(|id| id.0.as_str()),
                    track.album_title.as_deref(),
                    track.track_number.map(i64::from),
                    track.disc_number.map(i64::from),
                    track.duration_seconds.map(i64::from),
                    track.release_year,
                    source_kind,
                    source_payload,
                    timestamp_ms,
                ],
            )
            .await?;
        }
        OperationKind::AddTagToTrack { track_id, tag_id } => {
            tx.execute(
                r#"
                INSERT OR IGNORE INTO track_tags (track_id, tag_id, created_at_ms)
                VALUES (?1, ?2, ?3)
                "#,
                params![track_id.0.as_str(), tag_id.0.as_str(), timestamp_ms],
            )
            .await?;
            tx.execute(
                "UPDATE tags SET last_used = last_used + 1, updated_at_ms = ?1 WHERE id = ?2",
                params![timestamp_ms, tag_id.0.as_str()],
            )
            .await?;
        }
        OperationKind::RemoveTagFromTrack {
            track_id, tag_id, ..
        } => {
            tx.execute(
                "DELETE FROM track_tags WHERE track_id = ?1 AND tag_id = ?2",
                params![track_id.0.as_str(), tag_id.0.as_str()],
            )
            .await?;
        }
        OperationKind::RenameTag { tag_id, new_name } => {
            tx.execute(
                "UPDATE tags SET name = ?1, updated_at_ms = ?2 WHERE id = ?3",
                params![new_name.as_str(), timestamp_ms, tag_id.0.as_str()],
            )
            .await?;
        }
        OperationKind::MergeTags {
            source_tag_id,
            target_tag_id,
        } => {
            tx.execute(
                r#"
                INSERT OR IGNORE INTO track_tags (track_id, tag_id, created_at_ms)
                SELECT track_id, ?1, ?2 FROM track_tags WHERE tag_id = ?3
                "#,
                params![
                    target_tag_id.0.as_str(),
                    timestamp_ms,
                    source_tag_id.0.as_str()
                ],
            )
            .await?;
            tx.execute(
                "DELETE FROM track_tags WHERE tag_id = ?1",
                params![source_tag_id.0.as_str()],
            )
            .await?;
        }
        OperationKind::RecordListen { track_id, count } => {
            tx.execute(
                "UPDATE tracks SET listen_count = listen_count + ?1, updated_at_ms = ?2 WHERE id = ?3",
                params![*count as i64, timestamp_ms, track_id.0.as_str()],
            )
            .await?;
        }
        OperationKind::RecordListeningTime { track_id, seconds } => {
            tx.execute(
                "UPDATE tracks SET listening_seconds = listening_seconds + ?1, updated_at_ms = ?2 WHERE id = ?3",
                params![*seconds as i64, timestamp_ms, track_id.0.as_str()],
            )
            .await?;
        }
        OperationKind::UpdateTrackMetadata { track_id, title } => {
            if let Some(title) = title {
                tx.execute(
                    "UPDATE tracks SET title = ?1, updated_at_ms = ?2 WHERE id = ?3",
                    params![title.as_str(), timestamp_ms, track_id.0.as_str()],
                )
                .await?;
            }
        }
        OperationKind::SetCoverArt {
            track_id,
            blob_id,
            size_bytes,
        } => {
            upsert_blob_metadata(tx, blob_id, *size_bytes).await?;
            tx.execute(
                "UPDATE tracks SET cover_art_blob_id = ?1, updated_at_ms = ?2 WHERE id = ?3",
                params![blob_id.0.as_str(), timestamp_ms, track_id.0.as_str()],
            )
            .await?;
        }
    }
    Ok(())
}

async fn upsert_blob_metadata(
    tx: &Transaction,
    blob_id: &tape_core::BlobId,
    size_bytes: u64,
) -> Result<(), CatalogError> {
    tx.execute(
        r#"
        INSERT INTO blob_metadata (blob_id, size_bytes)
        VALUES (?1, ?2)
        ON CONFLICT(blob_id) DO UPDATE SET size_bytes = excluded.size_bytes
        "#,
        params![blob_id.0.as_str(), size_bytes as i64],
    )
    .await?;
    Ok(())
}

async fn upsert_artist_from_track(
    tx: &Transaction,
    track: &TrackRegistration,
    timestamp_ms: i64,
) -> Result<(), CatalogError> {
    tx.execute(
        r#"
        INSERT INTO artists (id, name, sort_name, created_at_ms, updated_at_ms)
        VALUES (?1, ?2, ?3, ?4, ?4)
        ON CONFLICT(id) DO UPDATE SET name = excluded.name, sort_name = excluded.sort_name, updated_at_ms = excluded.updated_at_ms
        "#,
        params![
            track.artist_id.0.as_str(),
            track.artist_name.as_str(),
            sort_key(&track.artist_name).as_str(),
            timestamp_ms,
        ],
    )
    .await?;
    Ok(())
}

async fn upsert_album_from_track(
    tx: &Transaction,
    track: &TrackRegistration,
    timestamp_ms: i64,
) -> Result<(), CatalogError> {
    let Some(album_id) = &track.album_id else {
        return Ok(());
    };
    let title = track.album_title.as_deref().unwrap_or("Unknown Album");
    tx.execute(
        r#"
        INSERT INTO albums (id, title, artist_id, year, cover_art_blob_id, created_at_ms, updated_at_ms)
        VALUES (?1, ?2, ?3, ?4, NULL, ?5, ?5)
        ON CONFLICT(id) DO UPDATE SET
            title = excluded.title,
            artist_id = excluded.artist_id,
            year = excluded.year,
            updated_at_ms = excluded.updated_at_ms
        "#,
        params![
            album_id.0.as_str(),
            title,
            track.artist_id.0.as_str(),
            track.release_year,
            timestamp_ms,
        ],
    )
    .await?;
    Ok(())
}

pub(crate) fn source_to_row(source: &TrackSource) -> Result<(&'static str, String), CatalogError> {
    let kind = match source {
        TrackSource::LocalFile { .. } => "local_file",
        TrackSource::CachedBlob { .. } => "cached_blob",
        TrackSource::RemoteBlob { .. } => "remote_blob",
        TrackSource::Missing => "missing",
    };
    Ok((kind, serde_json::to_string(source)?))
}

fn source_file_path(source: &TrackSource) -> Option<String> {
    match source {
        TrackSource::LocalFile { path } => Some(path.to_string_lossy().to_string()),
        TrackSource::CachedBlob { .. } | TrackSource::RemoteBlob { .. } | TrackSource::Missing => {
            None
        }
    }
}
