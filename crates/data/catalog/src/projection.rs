//! Operations become tables here, and only here: the rules of
//! ADR 0001, one function per kind. Every table but `operations`,
//! `library_info`, `schema_meta` and the device-local tables (`downloading`,
//! `pending_downloads`, `search_history`, see [`crate::schema`]) is written
//! by this module alone, and holds nothing a replay of the log would not give
//! back ([`crate::Catalog::rebuild`]). `tape-catalog-model` implements the same
//! rules in memory; `tests/model.rs` checks that both always agree.
//!
//! Operations reach here causally ready (checked by the caller), so every
//! track, tag or device they target was added before; a missing track or
//! tag row means it was deleted, and the operation changes nothing.

use std::collections::HashSet;

use tape_core::ops::{
    BlobId, Clock, DeviceId, MAX_FILES_PER_OPERATION, NewTrack, OpId, Operation, OperationKind,
    PlaySource, TagId, TagValue, TrackField, TrackId, TrackValue, Version, wire,
};
use turso::{Connection, Value, params, params_from_iter};

use crate::grouping;
use crate::log::{device_from_sql, device_to_sql};
use crate::{CatalogError, search};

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

/// Apply `operation` to the tables. `local` is this copy's device: its
/// membership is marked as such when its `AddDevice` is applied.
pub(crate) async fn apply(
    connection: &Connection,
    operation: &Operation,
    local: DeviceId,
    album_years: Option<&mut HashSet<String>>,
) -> Result<(), CatalogError> {
    let version = version_bytes(operation.version());
    match &operation.kind {
        OperationKind::Observed { clock } => {
            record_observed(connection, operation.author(), clock).await
        }
        OperationKind::RegisterTrack(track) => {
            register_track(connection, operation, track, &version, local, album_years).await?;
            Ok(())
        }
        OperationKind::SetTrackField { track, value } => {
            set_field(connection, *track, value, &version, album_years).await
        }
        OperationKind::ClearTrackField { track, field } => {
            clear_field(connection, *track, *field, &version, album_years).await
        }
        OperationKind::DeleteTrack { track } => delete_track(connection, *track, album_years).await,
        OperationKind::RecordPlay {
            track,
            listens,
            seconds,
        } => {
            record_play(
                connection,
                operation,
                *track,
                i64::from(*listens),
                i64::from(*seconds),
            )
            .await
        }
        OperationKind::RecordPlayIntent { source } => {
            let (kind, id) = match source {
                PlaySource::Album(id) => ("album", id.0.clone()),
                PlaySource::Artist(id) => ("artist", id.0.clone()),
                PlaySource::Tag(tag) => ("tag", tag_key(*tag)),
            };
            // A tag that was deleted has no row: nothing to record.
            connection
                .prepare_cached(r#"INSERT INTO play_intents (kind, id, last_played_ms)
                       SELECT ?1, ?2, ?3
                       WHERE ?1 != 'tag' OR EXISTS (SELECT 1 FROM tags WHERE id = ?2)
                       ON CONFLICT (kind, id) DO UPDATE SET last_played_ms = MAX(last_played_ms, excluded.last_played_ms)"#).await?
                .execute(params![kind, id, operation.timestamp.0 as i64],
                )
                .await?;
            Ok(())
        }
        OperationKind::RegisterTag { name, image } => {
            connection
                .prepare_cached(r#"INSERT INTO tags (id, name, name_v, description_v, image_blob_id, image_size, image_v, display_name, last_used)
                       VALUES (?1, ?2, ?3, ?3, ?4, ?5, ?3, ?2, COALESCE((SELECT MAX(last_used) FROM tags), 0) + 1)"#).await?
                .execute(params![tag_key(TagId(operation.id)), name.as_str(), version, blob_key(image.blob), image.size as i64],
                )
                .await?;
            refresh_display_names(connection, name).await
        }
        OperationKind::RenameTag { tag, name } => {
            rename_tag(connection, *tag, name, &version).await
        }
        OperationKind::DeleteTag { tag } => delete_tag(connection, *tag).await,
        OperationKind::SetArtistImage { artist, image } => {
            connection
                .execute(
                    "INSERT INTO artist_images (artist_id, image_blob_id, image_size, image_v, banner_blob_id, banner_size, banner_v)
                 VALUES (?1, ?2, ?3, ?4, NULL, NULL, ?5)
                 ON CONFLICT (artist_id) DO UPDATE SET image_blob_id = excluded.image_blob_id,
                     image_size = excluded.image_size, image_v = excluded.image_v
                 WHERE excluded.image_v > artist_images.image_v",
                    params![
                        artist.0.as_str(),
                        image.map(|i| blob_key(i.blob)),
                        image.map(|i| i.size as i64),
                        version,
                        Vec::<u8>::new()
                    ],
                )
                .await?;
            Ok(())
        }
        OperationKind::SetArtistBanner { artist, image } => {
            connection
                .execute(
                    "INSERT INTO artist_images (artist_id, image_blob_id, image_size, image_v, banner_blob_id, banner_size, banner_v)
                 VALUES (?1, NULL, NULL, ?5, ?2, ?3, ?4)
                 ON CONFLICT (artist_id) DO UPDATE SET banner_blob_id = excluded.banner_blob_id,
                     banner_size = excluded.banner_size, banner_v = excluded.banner_v
                 WHERE excluded.banner_v > artist_images.banner_v",
                    params![
                        artist.0.as_str(),
                        image.map(|i| blob_key(i.blob)),
                        image.map(|i| i.size as i64),
                        version,
                        Vec::<u8>::new()
                    ],
                )
                .await?;
            Ok(())
        }
        OperationKind::SetTagField { tag, value } => {
            match value {
                TagValue::Description(text) => {
                    connection.prepare_cached("UPDATE tags SET description = ?1, description_v = ?2 WHERE id = ?3 AND ?2 > description_v").await?.execute(params![text.as_str(), version, tag_key(*tag)]).await?;
                }
                TagValue::Image { blob, size } => {
                    connection.prepare_cached("UPDATE tags SET image_blob_id = ?1, image_size = ?2, image_v = ?3 WHERE id = ?4 AND ?3 > image_v").await?.execute(params![blob_key(*blob), *size as i64, version, tag_key(*tag)]).await?;
                }
            }
            Ok(())
        }
        OperationKind::ClearTagDescription { tag } => {
            connection
                .prepare_cached("UPDATE tags SET description = NULL, description_v = ?1 WHERE id = ?2 AND ?1 > description_v")
                .await?
                .execute(params![version, tag_key(*tag)])
                .await?;
            Ok(())
        }
        OperationKind::AddTagToTrack {
            track,
            tag,
            position,
        } => {
            add_tag(connection, operation.id, *track, *tag).await?;
            set_position(connection, *track, *tag, position, &version).await
        }
        OperationKind::MoveTrackInTag {
            track,
            tag,
            position,
        } => set_position(connection, *track, *tag, position, &version).await,
        OperationKind::RemoveTagFromTrack { track, tag } => {
            remove_tag(connection, operation, *track, *tag).await
        }
        OperationKind::AddDevice { device, key, name } => {
            // Pairing may supply two initial names. Once the member describes
            // itself, its description takes precedence in every delivery order.
            connection
                .prepare_cached(
                    r#"INSERT INTO devices (id, key, name, name_v, local, removed)
                       VALUES (?1, ?2, ?3, ?4, ?5, 0)
                       ON CONFLICT (id) DO UPDATE SET name = excluded.name, name_v = excluded.name_v
                       WHERE devices.platform IS NULL AND excluded.name_v > devices.name_v"#,
                )
                .await?
                .execute(params![
                    device_to_sql(*device),
                    key.0.to_vec(),
                    name.as_str(),
                    version,
                    *device == local
                ])
                .await?;
            Ok(())
        }
        OperationKind::DescribeDevice {
            device,
            name,
            platform,
        } => {
            connection
                .prepare_cached(
                    "UPDATE devices SET name = ?1, platform = ?2, name_v = ?3 \
                     WHERE id = ?4 AND (platform IS NULL OR name_v < ?3)",
                )
                .await?
                .execute(params![
                    name.as_str(),
                    *platform as u8 as i64,
                    version,
                    device_to_sql(*device)
                ])
                .await?;
            Ok(())
        }
        OperationKind::RemoveDevice { device } => {
            // Its row is there: whoever removed it had applied its
            // `AddDevice`, and so has this copy (causal delivery).
            connection
                .prepare_cached("UPDATE devices SET removed = 1 WHERE id = ?1")
                .await?
                .execute([device_to_sql(*device)])
                .await?;
            Ok(())
        }
        OperationKind::InitializeDiscoverySecret { secret } => {
            connection
                .prepare_cached(r#"INSERT INTO discovery_secret (id, secret, secret_v) VALUES (1, ?1, ?2)
                       ON CONFLICT (id) DO UPDATE SET secret = excluded.secret, secret_v = excluded.secret_v
                       WHERE excluded.secret_v < discovery_secret.secret_v"#).await?
                .execute(params![secret.0.to_vec(), version],
                )
                .await?;
            Ok(())
        }
        // One statement per table, whatever the list length: a statement per
        // blob made the writes of thousands of files slow on a phone. The SQL
        // text depends on the list length rounded up to a few shapes (see
        // `shape_len`), so the compiled statements are cached.
        OperationKind::AcquiredFiles { blobs } => {
            let device = device_to_sql(operation.author());
            // `?1` is the device, `?2..` the blobs.
            let rows = (2..shape_len(blobs.len()) + 2)
                .map(|index| format!("(?{index}, ?1)"))
                .collect::<Vec<_>>()
                .join(", ");
            let mut values = vec![Value::Integer(device)];
            values.extend(padded_blob_keys(blobs));
            connection
                .prepare_cached(&format!(
                    "INSERT OR IGNORE INTO remote_storage (blob_id, device) VALUES {rows}"
                ))
                .await?
                .execute(params_from_iter(values))
                .await?;
            if operation.author() == local {
                set_availability(connection, blobs, "local").await?;
            }
            Ok(())
        }
        OperationKind::ReleasedFiles { blobs } => {
            let mut values = vec![Value::Integer(device_to_sql(operation.author()))];
            values.extend(padded_blob_keys(blobs));
            connection
                .prepare_cached(&format!(
                    "DELETE FROM remote_storage WHERE device = ? AND blob_id IN ({})",
                    placeholders(shape_len(blobs.len()))
                ))
                .await?
                .execute(params_from_iter(values))
                .await?;
            if operation.author() == local {
                set_availability(connection, blobs, "remote").await?;
            }
            Ok(())
        }
    }
}

/// Refresh each affected album once, after all operations in the transaction.
pub(crate) async fn refresh_album_years(
    connection: &Connection,
    albums: HashSet<String>,
) -> Result<(), CatalogError> {
    if albums.is_empty() {
        return Ok(());
    }
    let mut read = connection
        .prepare_cached("SELECT MIN(year) FROM tracks WHERE album_id = ?1")
        .await?;
    let mut update = connection
        .prepare_cached(
            "UPDATE tracks SET album_year = ?2 WHERE album_id = ?1 AND album_year IS NOT ?2",
        )
        .await?;
    for album in albums {
        let year = {
            let mut rows = read.query([album.as_str()]).await?;
            let row = rows.next().await?.expect("MIN returns a row");
            row.get::<Option<i64>>(0)?
        };
        update.execute(params![album, year]).await?;
    }
    Ok(())
}

/// Build the derived structures once, from the final contents of the tables.
pub(crate) async fn finish_bulk(connection: &Connection) -> Result<(), CatalogError> {
    use crate::schema;

    schema::create_track_indexes(connection).await?;
    let mut albums = HashSet::new();
    let mut rows = connection
        .prepare_cached("SELECT DISTINCT album_id FROM tracks")
        .await?
        .query(())
        .await?;
    while let Some(row) = rows.next().await? {
        albums.insert(row.get(0)?);
    }
    drop(rows);
    refresh_album_years(connection, albums).await?;
    schema::create_views(connection).await?;

    connection
        .prepare_cached("DELETE FROM search_entries")
        .await?
        .execute(())
        .await?;
    for row in read_all(
        connection,
        "SELECT id, title, artist, album, album_artist FROM tracks ORDER BY id",
    )
    .await?
    {
        index_track_values(
            connection,
            &row.get::<String>(0)?,
            (
                &row.get::<String>(1)?,
                &row.get::<String>(2)?,
                row.get::<Option<String>>(3)?.as_deref(),
                row.get::<Option<String>>(4)?.as_deref(),
            ),
            None,
        )
        .await?;
    }
    for row in read_all(
        connection,
        "SELECT id, title, artist_id, artist FROM albums",
    )
    .await?
    {
        let artist_id: String = row.get(2)?;
        let artist: String = row.get(3)?;
        // The view supplies a display label for a blank credit. Search
        // folds the original blank credit to no terms.
        let credit = if artist_id == grouping::UNKNOWN_ARTIST_ID {
            ""
        } else {
            &artist
        };
        ensure_album_search(
            connection,
            &row.get::<String>(0)?,
            &row.get::<String>(1)?,
            credit,
        )
        .await?;
    }
    for row in read_all(connection, "SELECT id, name FROM artists").await? {
        ensure_artist_search(connection, &row.get::<String>(0)?, &row.get::<String>(1)?).await?;
    }
    schema::create_search_index(connection).await?;
    connection
        .execute("DELETE FROM schema_meta WHERE key = 'bulk_fill'", ())
        .await?;
    Ok(())
}

// Drain the read before changing search_entries on the same connection.
async fn read_all(connection: &Connection, sql: &str) -> Result<Vec<turso::Row>, CatalogError> {
    let mut rows = connection.query(sql, ()).await?;
    let mut result = Vec::new();
    while let Some(row) = rows.next().await? {
        result.push(row);
    }
    Ok(result)
}

/// `count` anonymous placeholders, for an `IN (...)` list.
fn placeholders(count: usize) -> String {
    vec!["?"; count].join(", ")
}

/// How many placeholders a statement over `count` blobs has: `count` rounded
/// up to the next power of two, up to 512, else `MAX_FILES_PER_OPERATION`.
/// Statements are cached by their SQL text, so a bounded set of lengths (11)
/// means each is compiled once instead of once per operation.
fn shape_len(count: usize) -> usize {
    debug_assert!((1..=MAX_FILES_PER_OPERATION).contains(&count));
    if count <= 512 {
        count.next_power_of_two()
    } else {
        MAX_FILES_PER_OPERATION
    }
}

/// The keys of `blobs`, the last one repeated up to `shape_len`. A repeated
/// blob changes nothing: `IN (...)` ignores duplicates, and a duplicate row of
/// the `INSERT OR IGNORE` is ignored.
fn padded_blob_keys(blobs: &[BlobId]) -> impl Iterator<Item = Value> + '_ {
    let last = blobs.last().copied();
    blobs
        .iter()
        .copied()
        .chain(last.into_iter().cycle())
        .take(shape_len(blobs.len()))
        .map(|blob| Value::Text(blob_key(blob)))
}

/// Mark the tracks of `blobs` (at most `MAX_FILES_PER_OPERATION`, so one
/// placeholder each stays under SQLite's bound-parameter limit) with
/// `availability`, `local` or `remote`, in one statement.
async fn set_availability(
    connection: &Connection,
    blobs: &[BlobId],
    availability: &str,
) -> Result<(), CatalogError> {
    let mut values = vec![Value::Text(availability.to_owned())];
    values.extend(padded_blob_keys(blobs));
    connection
        .prepare_cached(&format!(
            "UPDATE tracks SET availability = ? WHERE blob_id IN ({})",
            placeholders(shape_len(blobs.len()))
        ))
        .await?
        .execute(params_from_iter(values))
        .await?;
    Ok(())
}

async fn register_track(
    connection: &Connection,
    operation: &Operation,
    track: &NewTrack,
    version: &[u8],
    local: DeviceId,
    album_years: Option<&mut HashSet<String>>,
) -> Result<(), CatalogError> {
    let id = TrackId(operation.id);
    let key = track_key(id);
    // "Added at" is the registration's timestamp, so a rebuild gives the
    // same value.
    let added_at_ms = operation.timestamp.0 as i64;
    let sql = format!(
        r#"INSERT INTO tracks (
                   id, blob_id, size, duration_seconds, listens, loudness_v,
                   title, title_v, artist, artist_v, album, album_v, album_artist, album_artist_v,
                   track_number, track_number_v, disc_number, disc_number_v, year, year_v,
                   cover_blob_id, cover_size, cover_v, created_at_ms, artist_sort, album_artist_sort,
                   artist_sort_name, artist_sort_name_v, album_artist_sort_name, album_artist_sort_name_v,
                   artist_auto_sort, album_artist_auto_sort, album_artist_sort_override, availability,
                   artist_id, album_id, album_artist_id, lyrics, timed_lyrics)
               VALUES (?1, ?2, ?3, ?4, 0, X'', ?5, ?11, ?6, ?11, ?7, ?11, ?8, ?11, ?9, ?11, ?10, ?11, ?12, ?11,
                       ?21, ?22, ?11, ?13, COALESCE(?19, ?14), CASE WHEN ?8 IS NULL THEN NULL ELSE COALESCE(?20, ?15) END,
                       ?17, ?11, ?18, ?11, ?14, ?15, ?20,
                       CASE WHEN EXISTS (SELECT 1 FROM remote_storage WHERE blob_id = ?2 AND device = ?16)
                            THEN 'local' ELSE 'remote' END,
                       {artist_id}, {album_id}, {album_artist_id}, ?23, ?24){returning}"#,
        artist_id = grouping::artist_key("?6"),
        album_id = grouping::album_key("?6", "?7", "?8"),
        album_artist_id = grouping::artist_key("?8"),
        returning = if album_years.is_some() {
            " RETURNING artist_id, album_id, album_artist_id"
        } else {
            ""
        },
    );
    let values = params![
        key.as_str(),
        blob_key(track.blob),
        track.size as i64,
        i64::from(track.duration_seconds),
        track.title.as_str(),
        track.artist.as_str(),
        track.album.as_deref(),
        track.album_artist.as_deref(),
        track.track_number.map(i64::from),
        track.disc_number.map(i64::from),
        version.to_vec(),
        track.year.map(i64::from),
        added_at_ms,
        sort_key(&track.artist),
        track.album_artist.as_deref().map(sort_key),
        device_to_sql(local),
        track.artist_sort_name.as_deref(),
        track.album_artist_sort_name.as_deref(),
        track
            .artist_sort_name
            .as_deref()
            .map(|s| s.trim().to_lowercase()),
        track
            .album_artist_sort_name
            .as_deref()
            .map(|s| s.trim().to_lowercase()),
        track.cover.map(|cover| blob_key(cover.blob)),
        track.cover.map(|cover| cover.size as i64),
        track.lyrics.as_deref(),
        track
            .timed_lyrics
            .as_ref()
            .map(wire::encode_timed_lyrics)
            .transpose()
            .map_err(|error| CatalogError::Corrupt(format!("timed lyrics: {error}")))?,
    ];
    let mut statement = connection.prepare_cached(sql).await?;
    if let Some(album_years) = album_years {
        let ids = {
            let mut rows = statement.query(values).await?;
            let row = rows
                .next()
                .await?
                .expect("INSERT returns the new identities");
            let ids = (
                row.get::<String>(0)?,
                row.get::<String>(1)?,
                row.get::<Option<String>>(2)?,
            );
            rows.next().await?;
            ids
        };
        index_track_values(
            connection,
            &key,
            (
                &track.title,
                &track.artist,
                track.album.as_deref(),
                track.album_artist.as_deref(),
            ),
            Some((&ids.0, &ids.1, ids.2.as_deref())),
        )
        .await?;
        album_years.insert(ids.1);
    } else {
        statement.execute(values).await?;
    }
    Ok(())
}

/// Lower-case articles a name sorts without, when a word follows.
const ARTICLES: [&str; 15] = [
    "the", "a", "an", "le", "la", "les", "der", "die", "das", "el", "los", "las", "il", "lo", "gli",
];
/// Articles that need no space after them (`l'impératrice`).
const ELIDED_ARTICLES: [&str; 2] = ["l'", "l’"];

/// How a name sorts: without surrounding spaces and one leading article
/// (`The Cure` at C), in lower case (Unicode, which SQLite's `lower()` is
/// not). An article alone is the name. Stored next to the artist and album
/// artist, which the views sort by.
fn sort_key(name: &str) -> String {
    let key = name.trim().to_lowercase();
    let spaced = ARTICLES
        .iter()
        .filter_map(|article| key.strip_prefix(article)?.strip_prefix(char::is_whitespace));
    let elided = ELIDED_ARTICLES
        .iter()
        .filter_map(|article| key.strip_prefix(article));
    match spaced.chain(elided).next().map(str::trim_start) {
        Some(rest) if !rest.is_empty() => rest.to_owned(),
        _ => key,
    }
}

/// The assignments that write a field, with what derives from it
/// (`artist_id`, `album_id`) computed from the row itself; the number of
/// values they take, as `?3`, `?4`, ... (`?1` is the version, `?2` the
/// track); and the field's version column. A right-hand side sees the row as
/// it was: where the new name is needed, it is the parameter. Clearing is
/// the same statement with NULLs.
fn field_assignments(field: TrackField) -> (String, usize, &'static str) {
    let (assignments, count, version) = match field {
        // ?3 name, ?4 sort key
        TrackField::Artist => (
            "artist = ?3, artist_auto_sort = ?4,
             artist_sort = CASE WHEN artist_sort_name IS NULL THEN ?4 ELSE artist_sort END, artist_v = ?1",
            2,
            "artist_v",
        ),
        TrackField::AlbumArtist => (
            "album_artist = ?3, album_artist_auto_sort = ?4,
             album_artist_sort = CASE WHEN ?3 IS NULL THEN NULL WHEN album_artist_sort_name IS NULL THEN ?4 ELSE album_artist_sort_override END,
             album_artist_v = ?1",
            2,
            "album_artist_v",
        ),
        TrackField::ArtistSortName => (
            "artist_sort_name = ?3, artist_sort = COALESCE(?4, artist_auto_sort),
             artist_sort_name_v = ?1",
            2,
            "artist_sort_name_v",
        ),
        TrackField::AlbumArtistSortName => (
            "album_artist_sort_name = ?3, album_artist_sort_override = ?4,
             album_artist_sort = CASE WHEN album_artist IS NULL THEN NULL ELSE COALESCE(?4, album_artist_auto_sort) END,
             album_artist_sort_name_v = ?1",
            2,
            "album_artist_sort_name_v",
        ),
        TrackField::Title => ("title = ?3, title_v = ?1", 1, "title_v"),
        TrackField::Album => ("album = ?3, album_v = ?1", 1, "album_v"),
        TrackField::TrackNumber => (
            "track_number = ?3, track_number_v = ?1",
            1,
            "track_number_v",
        ),
        TrackField::DiscNumber => ("disc_number = ?3, disc_number_v = ?1", 1, "disc_number_v"),
        TrackField::Year => ("year = ?3, year_v = ?1", 1, "year_v"),
        TrackField::Cover => (
            "cover_blob_id = ?3, cover_size = ?4, cover_v = ?1",
            2,
            "cover_v",
        ),
        TrackField::Loudness => ("loudness = ?3, loudness_v = ?1", 1, "loudness_v"),
    };
    let (artist, album, album_artist) = match field {
        TrackField::Artist => ("?3", "album", "album_artist"),
        TrackField::Album => ("artist", "?3", "album_artist"),
        TrackField::AlbumArtist => ("artist", "album", "?3"),
        _ => return (assignments.to_owned(), count, version),
    };
    (
        format!(
            "{assignments}, artist_id = {}, album_id = {}, album_artist_id = {}",
            grouping::artist_key(artist),
            grouping::album_key(artist, album, album_artist),
            grouping::artist_key(album_artist)
        ),
        count,
        version,
    )
}

async fn set_field(
    connection: &Connection,
    track: TrackId,
    value: &TrackValue,
    version: &[u8],
    album_years: Option<&mut HashSet<String>>,
) -> Result<(), CatalogError> {
    let text = |text: &str| Value::Text(text.to_owned());
    let values = match value {
        TrackValue::ArtistSortName(name) | TrackValue::AlbumArtistSortName(name) => {
            vec![text(name), text(&name.trim().to_lowercase())]
        }
        TrackValue::Title(title) => vec![text(title)],
        TrackValue::Album(album) => vec![text(album)],
        TrackValue::Artist(name) | TrackValue::AlbumArtist(name) => {
            vec![text(name), text(&sort_key(name))]
        }
        TrackValue::TrackNumber(number)
        | TrackValue::DiscNumber(number)
        | TrackValue::Year(number) => vec![Value::Integer(i64::from(*number))],
        TrackValue::Cover { blob, size } => {
            vec![Value::Text(blob_key(*blob)), Value::Integer(*size as i64)]
        }
        TrackValue::Loudness(loudness) => vec![Value::Integer(i64::from(loudness.hundredths()))],
    };
    write_field(
        connection,
        track,
        value.field(),
        values,
        version,
        album_years,
    )
    .await
}

async fn clear_field(
    connection: &Connection,
    track: TrackId,
    field: TrackField,
    version: &[u8],
    album_years: Option<&mut HashSet<String>>,
) -> Result<(), CatalogError> {
    if !field.is_clearable() {
        return Ok(());
    }
    let nulls = vec![Value::Null; field_assignments(field).1];
    write_field(connection, track, field, nulls, version, album_years).await
}

/// Last writer wins: the new values are written only if `version` is
/// higher than the field's.
async fn write_field(
    connection: &Connection,
    track: TrackId,
    field: TrackField,
    values: Vec<Value>,
    version: &[u8],
    album_years: Option<&mut HashSet<String>>,
) -> Result<(), CatalogError> {
    let key = track_key(track);
    let affects_grouping = matches!(
        field,
        TrackField::Artist | TrackField::Album | TrackField::AlbumArtist
    );
    let old = if affects_grouping && album_years.is_some() {
        read_track_identities(connection, &key).await?
    } else {
        None
    };
    let (set, count, version_column) = field_assignments(field);
    debug_assert_eq!(count, values.len());
    let mut parameters = vec![Value::Blob(version.to_vec()), Value::Text(key.clone())];
    parameters.extend(values);
    let changed = connection
        .prepare_cached(&format!(
            "UPDATE tracks SET {set} WHERE id = ?2 AND {version_column} < ?1"
        ))
        .await?
        .execute(turso::params_from_iter(parameters))
        .await?;
    let Some(album_years) = album_years.filter(|_| changed != 0) else {
        return Ok(());
    };
    if (affects_grouping || field == TrackField::Title)
        && let Some(album) = index_track(connection, &key, affects_grouping).await?
    {
        album_years.insert(album);
    }
    if let Some(old) = old {
        album_years.insert(old.1.clone());
        prune_identities(connection, old).await?;
    }
    if field == TrackField::Year
        && let Some((_, album, _)) = read_track_identities(connection, &key).await?
    {
        album_years.insert(album);
    }
    Ok(())
}

async fn delete_track(
    connection: &Connection,
    track: TrackId,
    album_years: Option<&mut HashSet<String>>,
) -> Result<(), CatalogError> {
    let key = track_key(track);
    let old = if album_years.is_some() {
        read_track_identities(connection, &key).await?
    } else {
        None
    };
    connection
        .prepare_cached("DELETE FROM track_tag_positions WHERE track_id = ?1")
        .await?
        .execute([key.as_str()])
        .await?;
    connection
        .prepare_cached("DELETE FROM track_tag_associations WHERE track_id = ?1")
        .await?
        .execute([key.as_str()])
        .await?;
    connection
        .prepare_cached("DELETE FROM plays WHERE track_id = ?1")
        .await?
        .execute([key.as_str()])
        .await?;
    connection
        .prepare_cached("DELETE FROM tracks WHERE id = ?1")
        .await?
        .execute([key.as_str()])
        .await?;
    if let Some(album_years) = album_years {
        connection
            .prepare_cached("DELETE FROM search_entries WHERE key = ?1")
            .await?
            .execute([track_search_key(&key)])
            .await?;
        if let Some(old) = old {
            album_years.insert(old.1.clone());
            prune_identities(connection, old).await?;
        }
    }
    Ok(())
}

fn track_search_key(track_id: &str) -> String {
    format!("track:{track_id}")
}

fn album_search_key(album_id: &str) -> String {
    format!("album:{album_id}")
}

fn artist_search_key(artist_id: &str) -> String {
    format!("artist:{artist_id}")
}

async fn read_track_identities(
    connection: &Connection,
    track_id: &str,
) -> Result<Option<(String, String, Option<String>)>, CatalogError> {
    let mut rows = connection
        .prepare_cached("SELECT artist_id, album_id, album_artist_id FROM tracks WHERE id = ?1")
        .await?
        .query([track_id])
        .await?;
    let Some(row) = rows.next().await? else {
        return Ok(None);
    };
    Ok(Some((row.get(0)?, row.get(1)?, row.get(2)?)))
}

/// Upsert the track's row in `search_entries` and, when `include_groups` is
/// set, ensure its album and artist(s) exist there too.
async fn index_track(
    connection: &Connection,
    track_id: &str,
    include_groups: bool,
) -> Result<Option<String>, CatalogError> {
    let mut rows = connection
        .prepare_cached(
            "SELECT title, artist, album, album_artist, artist_id, album_id, album_artist_id \
             FROM tracks WHERE id = ?1",
        )
        .await?
        .query([track_id])
        .await?;
    let Some(row) = rows.next().await? else {
        return Ok(None);
    };
    let title: String = row.get(0)?;
    let artist: String = row.get(1)?;
    let album: Option<String> = row.get(2)?;
    let album_artist: Option<String> = row.get(3)?;
    let artist_id: String = row.get(4)?;
    let album_id: String = row.get(5)?;
    let album_artist_id: Option<String> = row.get(6)?;
    drop(rows);

    index_track_values(
        connection,
        track_id,
        (&title, &artist, album.as_deref(), album_artist.as_deref()),
        include_groups.then_some((&artist_id, &album_id, album_artist_id.as_deref())),
    )
    .await?;
    Ok(include_groups.then_some(album_id))
}

async fn index_track_values(
    connection: &Connection,
    track_id: &str,
    (title, artist, album, album_artist): (&str, &str, Option<&str>, Option<&str>),
    groups: Option<(&str, &str, Option<&str>)>,
) -> Result<(), CatalogError> {
    let mut fields = vec![title, artist];
    if let Some(album) = album {
        fields.push(album);
    }
    if let Some(album_artist) = album_artist {
        fields.push(album_artist);
    }
    connection
        .prepare_cached(
            r#"INSERT INTO search_entries (key, kind, entity_id, search_text)
               VALUES (?1, 'track', ?2, ?3)
               ON CONFLICT (key) DO UPDATE SET search_text = excluded.search_text"#,
        )
        .await?
        .execute(params![
            track_search_key(track_id),
            track_id,
            search::indexed_fields(&fields),
        ])
        .await?;

    if let Some((artist_id, album_id, album_artist_id)) = groups {
        if let Some(album) = album {
            ensure_album_search(connection, album_id, album, album_artist.unwrap_or(artist))
                .await?;
        }
        ensure_artist_search(connection, artist_id, artist).await?;
        if let (Some(aa_id), Some(aa_name)) = (album_artist_id, album_artist) {
            ensure_artist_search(connection, aa_id, aa_name).await?;
        }
    }
    Ok(())
}

async fn ensure_album_search(
    connection: &Connection,
    album_id: &str,
    album: &str,
    credit: &str,
) -> Result<(), CatalogError> {
    if !grouping::is_unknown_album(album_id) {
        connection
            .prepare_cached(
                r#"INSERT INTO search_entries (key, kind, entity_id, search_text)
                   VALUES (?1, 'album', ?2, ?3)
                   ON CONFLICT (key) DO NOTHING"#,
            )
            .await?
            .execute(params![
                album_search_key(album_id),
                album_id,
                search::indexed_fields(&[album, credit]),
            ])
            .await?;
    }
    Ok(())
}

async fn ensure_artist_search(
    connection: &Connection,
    artist_id: &str,
    name: &str,
) -> Result<(), CatalogError> {
    if artist_id == grouping::UNKNOWN_ARTIST_ID {
        return Ok(());
    }
    connection
        .prepare_cached(
            r#"INSERT INTO search_entries (key, kind, entity_id, search_text)
               VALUES (?1, 'artist', ?2, ?3)
               ON CONFLICT (key) DO NOTHING"#,
        )
        .await?
        .execute(params![
            artist_search_key(artist_id),
            artist_id,
            search::indexed_fields(&[name]),
        ])
        .await?;
    Ok(())
}

async fn prune_identities(
    connection: &Connection,
    (artist_id, album_id, album_artist_id): (String, String, Option<String>),
) -> Result<(), CatalogError> {
    connection
        .prepare_cached(
            "DELETE FROM search_entries \
             WHERE key = ?1 AND NOT EXISTS (SELECT 1 FROM tracks WHERE album_id = ?2)",
        )
        .await?
        .execute(params![album_search_key(&album_id), album_id])
        .await?;
    prune_artist_search(connection, &artist_id).await?;
    if let Some(album_artist_id) = album_artist_id {
        prune_artist_search(connection, &album_artist_id).await?;
    }
    Ok(())
}

async fn prune_artist_search(connection: &Connection, artist_id: &str) -> Result<(), CatalogError> {
    connection
        .prepare_cached(
            "DELETE FROM search_entries \
             WHERE key = ?1 \
               AND NOT EXISTS (SELECT 1 FROM tracks WHERE artist_id = ?2) \
               AND NOT EXISTS (SELECT 1 FROM tracks WHERE album_artist_id = ?2)",
        )
        .await?
        .execute(params![artist_search_key(artist_id), artist_id])
        .await?;
    Ok(())
}

/// One row for the operation, unless the track was deleted.
async fn record_play(
    connection: &Connection,
    operation: &Operation,
    track: TrackId,
    listens: i64,
    seconds: i64,
) -> Result<(), CatalogError> {
    let key = track_key(track);
    connection
        .prepare_cached(
            r#"INSERT INTO plays (id, track_id, device, at_ms, listens, seconds)
               SELECT ?1, ?2, ?3, ?4, ?5, ?6
               WHERE EXISTS (SELECT 1 FROM tracks WHERE id = ?2)"#,
        )
        .await?
        .execute(params![
            operation.id.to_text(),
            key.as_str(),
            device_to_sql(operation.author()),
            operation.timestamp.0 as i64,
            listens,
            seconds
        ])
        .await?;
    if listens != 0 {
        connection
            .prepare_cached("UPDATE tracks SET listens = listens + ?1 WHERE id = ?2")
            .await?
            .execute(params![listens, key.as_str()])
            .await?;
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
        .prepare_cached("SELECT name FROM tags WHERE id = ?1")
        .await?
        .query([key.as_str()])
        .await?;
    let Some(row) = rows.next().await? else {
        return Ok(()); // deleted
    };
    let old_name: String = row.get(0)?;
    drop(rows);
    connection
        .prepare_cached("UPDATE tags SET name = ?1, name_v = ?2 WHERE id = ?3 AND name_v < ?2")
        .await?
        .execute(params![name, version.to_vec(), key.as_str()])
        .await?;
    refresh_display_names(connection, &old_name).await?;
    refresh_display_names(connection, name).await
}

async fn delete_tag(connection: &Connection, tag: TagId) -> Result<(), CatalogError> {
    let key = tag_key(tag);
    connection
        .prepare_cached("DELETE FROM track_tag_positions WHERE tag_id = ?1")
        .await?
        .execute([key.as_str()])
        .await?;
    connection
        .prepare_cached("DELETE FROM play_intents WHERE kind = 'tag' AND id = ?1")
        .await?
        .execute([key.as_str()])
        .await?;
    let mut rows = connection
        .prepare_cached("SELECT name FROM tags WHERE id = ?1")
        .await?
        .query([key.as_str()])
        .await?;
    let name: Option<String> = match rows.next().await? {
        Some(row) => Some(row.get(0)?),
        None => None,
    };
    drop(rows);
    connection
        .prepare_cached("DELETE FROM track_tag_associations WHERE tag_id = ?1")
        .await?
        .execute([key.as_str()])
        .await?;
    connection
        .prepare_cached("DELETE FROM tags WHERE id = ?1")
        .await?
        .execute([key.as_str()])
        .await?;
    if let Some(name) = name {
        refresh_display_names(connection, &name).await?;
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
        .prepare_cached(r#"INSERT INTO track_tag_associations (track_id, tag_id, device, last_add)
               SELECT ?1, ?2, ?3, ?4
               WHERE EXISTS (SELECT 1 FROM tracks WHERE id = ?1)
                 AND EXISTS (SELECT 1 FROM tags WHERE id = ?2)
               ON CONFLICT (track_id, tag_id, device) DO UPDATE SET last_add = MAX(last_add, excluded.last_add)"#).await?
        .execute(params![track_key(track), tag_key(tag), device_to_sql(id.device), i64::from(id.sequence)],
        )
        .await?;
    // Local ordering preference: recently used tags first.
    connection
        .prepare_cached(
            "UPDATE tags SET last_used = (SELECT MAX(last_used) FROM tags) + 1 WHERE id = ?1",
        )
        .await?
        .execute([tag_key(tag)])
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
    let basis = basis(connection, operation).await?;
    let mut rows = connection
        .prepare_cached("SELECT device, last_add FROM track_tag_associations WHERE track_id = ?1 AND tag_id = ?2").await?
        .query(params![track_key(track), tag_key(tag)],
        )
        .await?;
    let mut seen = Vec::new();
    while let Some(row) = rows.next().await? {
        let device = device_from_sql(row.get(0)?);
        let last_add: i64 = row.get(1)?;
        if basis.contains(OpId::new(device, last_add as u32)) {
            seen.push(device);
        }
    }
    drop(rows);
    for device in seen {
        connection
            .prepare_cached("DELETE FROM track_tag_associations WHERE track_id = ?1 AND tag_id = ?2 AND device = ?3").await?
            .execute(params![track_key(track), tag_key(tag), device_to_sql(device)],
            )
            .await?;
    }
    Ok(())
}

/// Keep the author's latest `Observed` clock in the `observed` table.
async fn record_observed(
    connection: &Connection,
    author: DeviceId,
    clock: &Clock,
) -> Result<(), CatalogError> {
    let author = device_to_sql(author);
    connection
        .prepare_cached("DELETE FROM observed WHERE author = ?1")
        .await?
        .execute([author])
        .await?;
    for (device, sequence) in clock.iter() {
        connection
            .prepare_cached("INSERT INTO observed (author, device, sequence) VALUES (?1, ?2, ?3)")
            .await?
            .execute(params![author, device_to_sql(device), i64::from(sequence)])
            .await?;
    }
    Ok(())
}

/// What the author of `operation` had seen: its latest `Observed` (from the
/// `observed` table, which holds it as long as `operation` is not applied)
/// plus its own previous operations.
async fn basis(connection: &Connection, operation: &Operation) -> Result<Clock, CatalogError> {
    let author = operation.author();
    let mut rows = connection
        .prepare_cached("SELECT device, sequence FROM observed WHERE author = ?1")
        .await?
        .query([device_to_sql(author)])
        .await?;
    let mut basis = Clock::new();
    while let Some(row) = rows.next().await? {
        let device = device_from_sql(row.get(0)?);
        let sequence: i64 = row.get(1)?;
        basis.observe(OpId::new(device, sequence as u32));
    }
    basis.set(author, operation.id.sequence - 1);
    Ok(basis)
}

/// Live tags sharing `name`, ordered by the version of their name: the first
/// shows `name`, the next ones `name - 1`, `name - 2`, ...
async fn refresh_display_names(connection: &Connection, name: &str) -> Result<(), CatalogError> {
    let mut rows = connection
        .prepare_cached("SELECT id FROM tags WHERE name = ?1 ORDER BY name_v, id")
        .await?
        .query([name])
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
            .prepare_cached("UPDATE tags SET display_name = ?1 WHERE id = ?2")
            .await?
            .execute(params![display_name, id.as_str()])
            .await?;
    }
    Ok(())
}
async fn set_position(
    connection: &Connection,
    track: TrackId,
    tag: TagId,
    position: &tape_core::ops::Position,
    version: &[u8],
) -> Result<(), CatalogError> {
    connection
        .prepare_cached(
            "INSERT INTO track_tag_positions (tag_id, track_id, position, position_v)
         SELECT ?1, ?2, ?3, ?4
         WHERE EXISTS (SELECT 1 FROM tracks WHERE id = ?2)
           AND EXISTS (SELECT 1 FROM tags WHERE id = ?1)
         ON CONFLICT (tag_id, track_id) DO UPDATE
         SET position = excluded.position, position_v = excluded.position_v
         WHERE excluded.position_v > track_tag_positions.position_v",
        )
        .await?
        .execute(params![
            tag_key(tag),
            track_key(track),
            position.as_bytes().to_vec(),
            version.to_vec()
        ])
        .await?;
    Ok(())
}

#[cfg(test)]
mod tests;
