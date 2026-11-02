//! Rows computed locally from the projection: albums, artists, the
//! `artist_id` / `album_id` columns of tracks, and tag display names. They
//! are not replicated, and their ids only mean something on this device.

use libsql::{Connection, params};
use tape_core::ops::TrackId;

use crate::CatalogError;
use crate::projection::track_key;

/// What a track contributes to: its album and the artists it names.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Grouping {
    album_id: Option<String>,
    artists: Vec<String>,
}

fn fnv(text: &str) -> u64 {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in text.bytes() {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(0x0100_0000_01b3);
    }
    hash
}

pub(crate) fn artist_id(name: &str) -> String {
    format!("artist:{:016x}", fnv(name))
}

/// An album is its title and its album artist (the track artist when the
/// track has no album artist).
pub(crate) fn album_id(album_artist: &str, title: &str) -> String {
    format!(
        "album:{:016x}",
        fnv(&format!("{album_artist}\u{1f}{title}"))
    )
}

pub(crate) fn sort_key(value: &str) -> String {
    value.trim().to_lowercase()
}

/// The grouping of a track as currently stored, if the track exists.
pub(crate) async fn grouping(
    connection: &Connection,
    track: TrackId,
) -> Result<Option<Grouping>, CatalogError> {
    let mut rows = connection
        .query(
            "SELECT album_id, artist, album_artist FROM tracks WHERE id = ?1",
            [track_key(track)],
        )
        .await?;
    let Some(row) = rows.next().await? else {
        return Ok(None);
    };
    let mut artists = vec![row.get::<String>(1)?];
    artists.extend(row.get::<Option<String>>(2)?);
    Ok(Some(Grouping {
        album_id: row.get(0)?,
        artists,
    }))
}

/// Recompute a track's local ids after its fields changed, then the albums
/// and artists it belonged to (`before`) and belongs to now.
pub(crate) async fn refresh_track(
    connection: &Connection,
    track: TrackId,
    before: Option<Grouping>,
) -> Result<(), CatalogError> {
    let key = track_key(track);
    let mut rows = connection
        .query(
            "SELECT artist, album, album_artist FROM tracks WHERE id = ?1",
            [key.as_str()],
        )
        .await?;
    let mut groups: Vec<Grouping> = before.into_iter().collect();
    if let Some(row) = rows.next().await? {
        let artist: String = row.get(0)?;
        let album: Option<String> = row.get(1)?;
        let album_artist: Option<String> = row.get(2)?;
        drop(rows);
        let new_album_id = album
            .as_deref()
            .map(|title| album_id(album_artist.as_deref().unwrap_or(&artist), title));
        connection
            .execute(
                "UPDATE tracks SET artist_id = ?1, album_id = ?2 WHERE id = ?3",
                params![artist_id(&artist), new_album_id.clone(), key.as_str()],
            )
            .await?;
        let mut artists = vec![artist];
        artists.extend(album_artist);
        groups.push(Grouping {
            album_id: new_album_id,
            artists,
        });
    }
    refresh_groups(connection, &groups).await
}

pub(crate) async fn refresh_groups(
    connection: &Connection,
    groups: &[Grouping],
) -> Result<(), CatalogError> {
    let mut albums: Vec<&str> = groups
        .iter()
        .filter_map(|g| g.album_id.as_deref())
        .collect();
    albums.sort_unstable();
    albums.dedup();
    for album in albums {
        refresh_album(connection, album).await?;
    }
    let mut artists: Vec<&str> = groups
        .iter()
        .flat_map(|g| g.artists.iter().map(String::as_str))
        .collect();
    artists.sort_unstable();
    artists.dedup();
    for artist in artists {
        refresh_artist(connection, artist).await?;
    }
    Ok(())
}

async fn refresh_album(connection: &Connection, id: &str) -> Result<(), CatalogError> {
    connection
        .execute("DELETE FROM albums WHERE id = ?1", [id])
        .await?;
    let mut rows = connection
        .query(
            r#"SELECT album, COALESCE(album_artist, artist), MIN(year), MIN(created_at_ms),
                      (SELECT cover_blob_id FROM tracks covered
                       WHERE covered.album_id = ?1 AND covered.cover_blob_id IS NOT NULL
                       ORDER BY covered.disc_number, covered.track_number, covered.id LIMIT 1)
               FROM tracks WHERE album_id = ?1"#,
            [id],
        )
        .await?;
    let Some(row) = rows.next().await? else {
        return Ok(());
    };
    let Some(title) = row.get::<Option<String>>(0)? else {
        return Ok(()); // no track left in this album
    };
    let artist: String = row.get(1)?;
    let year: Option<i64> = row.get(2)?;
    let created_at_ms: i64 = row.get(3)?;
    let cover: Option<String> = row.get(4)?;
    drop(rows);
    connection
        .execute(
            "INSERT INTO albums (id, title, artist_id, year, cover_art_blob_id, created_at_ms) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![id, title, artist_id(&artist), year, cover, created_at_ms],
        )
        .await?;
    Ok(())
}

async fn refresh_artist(connection: &Connection, name: &str) -> Result<(), CatalogError> {
    let id = artist_id(name);
    connection
        .execute("DELETE FROM artists WHERE id = ?1", [id.as_str()])
        .await?;
    connection
        .execute(
            r#"INSERT INTO artists (id, name, sort_name)
               SELECT ?1, ?2, ?3
               WHERE EXISTS (SELECT 1 FROM tracks WHERE artist = ?2 OR album_artist = ?2)"#,
            params![id.as_str(), name, sort_key(name)],
        )
        .await?;
    Ok(())
}

/// Live tags sharing `name`, ordered by the version of their name: the first
/// shows `name`, the next ones `name - 1`, `name - 2`, ...
pub(crate) async fn refresh_display_names(
    connection: &Connection,
    name: &str,
) -> Result<(), CatalogError> {
    let mut rows = connection
        .query(
            "SELECT id FROM tags WHERE name = ?1 ORDER BY name_v, id",
            [name],
        )
        .await?;
    let mut ids = Vec::new();
    while let Some(row) = rows.next().await? {
        ids.push(row.get::<String>(0)?);
    }
    drop(rows);
    for (rank, id) in ids.iter().enumerate() {
        let display_name = if rank == 0 {
            name.to_owned()
        } else {
            format!("{name} - {rank}")
        };
        connection
            .execute(
                "UPDATE tags SET display_name = ?1 WHERE id = ?2",
                params![display_name, id.as_str()],
            )
            .await?;
    }
    Ok(())
}
