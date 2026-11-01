use libsql::{Connection, Rows, params_from_iter};
use tape_core::legacy::Track;
use tape_core::{ArtistId, BlobId, TagId, TrackId};

use crate::CatalogError;
use crate::util::{option_id, source_from_row};

pub(crate) async fn read_tracks(rows: &mut Rows) -> Result<Vec<Track>, CatalogError> {
    let mut tracks = Vec::new();
    while let Some(row) = rows.next().await? {
        let id = TrackId(row.get(0)?);
        tracks.push(Track {
            id,
            blob_id: BlobId(row.get::<Option<String>>(1)?.unwrap_or_default()),
            blob_size_bytes: row.get::<i64>(2)? as u64,
            title: row.get(4)?,
            artist_id: ArtistId(row.get::<Option<String>>(5)?.unwrap_or_default()),
            artist_name: row.get(6)?,
            album_id: option_id(row.get::<Option<String>>(7)?),
            album_title: row.get(8)?,
            track_number: row.get::<Option<i64>>(9)?.map(|value| value as u32),
            disc_number: row.get::<Option<i64>>(10)?.map(|value| value as u32),
            duration_seconds: row.get::<Option<i64>>(11)?.map(|value| value as u32),
            release_year: row.get(12)?,
            cover_art: option_id(row.get::<Option<String>>(13)?),
            cover_art_size_bytes: row.get::<Option<i64>>(14)?.map(|value| value as u64),
            source: source_from_row(row.get(15)?, row.get(16)?)?,
            tags: Vec::new(),
            listen_count: row.get::<i64>(17)? as u64,
            listening_seconds: row.get::<i64>(18)? as u64,
        });
    }
    Ok(tracks)
}

pub(crate) async fn attach_track_tags(
    connection: &Connection,
    tracks: &mut [Track],
) -> Result<(), CatalogError> {
    if tracks.is_empty() {
        return Ok(());
    }

    let mut sql = String::from("SELECT track_id, tag_id FROM track_tags WHERE track_id IN (");
    let mut params = Vec::new();
    for (index, track) in tracks.iter().enumerate() {
        if index > 0 {
            sql.push_str(", ");
        }
        sql.push('?');
        params.push(libsql::Value::Text(track.id.0.clone()));
    }
    sql.push_str(") ORDER BY tag_id ASC");

    let mut rows = connection.query(&sql, params_from_iter(params)).await?;
    while let Some(row) = rows.next().await? {
        let track_id = TrackId(row.get(0)?);
        let tag_id = TagId(row.get(1)?);
        if let Some(track) = tracks.iter_mut().find(|track| track.id == track_id) {
            track.tags.push(tag_id);
        }
    }

    Ok(())
}
