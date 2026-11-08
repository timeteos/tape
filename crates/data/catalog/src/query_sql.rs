use libsql::Value;
use tape_core::{AlbumSort, TrackFilter, TrackQuery, TrackSort, TrackSortOrder};

use crate::CatalogError;

#[derive(Debug, Clone)]
pub struct SqlQuery {
    pub sql: String,
    pub params: Vec<Value>,
}

pub fn tracks_query(query: TrackQuery) -> Result<SqlQuery, CatalogError> {
    let mut builder = SqlBuilder::default();
    let where_sql = builder.track_filter(&query.filter, "tracks")?;
    let mut sql = String::from(
        r#"
        SELECT tracks.id, tracks.blob_id, tracks.size, tracks.duration_seconds, tracks.title,
               tracks.artist_id, tracks.artist, tracks.album_id, tracks.album, tracks.album_artist,
               tracks.track_number, tracks.disc_number, tracks.year,
               tracks.cover_blob_id, tracks.cover_size, tracks.listen_count, tracks.listening_seconds
        FROM tracks
        LEFT JOIN albums ON albums.id = tracks.album_id
        "#,
    );

    if let Some(where_sql) = where_sql {
        sql.push_str(" WHERE ");
        sql.push_str(&where_sql);
    }

    sql.push_str(&track_order_by(&query.sort));
    append_pagination(&mut sql, &mut builder.params, query.limit, query.offset);

    Ok(SqlQuery {
        sql,
        params: builder.params,
    })
}

pub fn track_view_rows_query(query: TrackQuery) -> Result<SqlQuery, CatalogError> {
    let mut builder = SqlBuilder::default();
    let where_sql = builder.track_filter(&query.filter, "tracks")?;
    let mut sql = String::from(
        r#"
        SELECT
            tracks.id,
            tracks.blob_id,
            tracks.size,
            tracks.title,
            tracks.artist_id,
            tracks.artist,
            tracks.album_id,
            tracks.album,
            COALESCE(tracks.cover_blob_id, albums.cover_art_blob_id),
            COALESCE(
                tracks.cover_size,
                (SELECT covered.cover_size FROM tracks covered
                 WHERE covered.cover_blob_id = albums.cover_art_blob_id LIMIT 1)
            ),
            tracks.duration_seconds
        FROM tracks
        LEFT JOIN albums ON albums.id = tracks.album_id
        "#,
    );

    if let Some(where_sql) = where_sql {
        sql.push_str(" WHERE ");
        sql.push_str(&where_sql);
    }

    sql.push_str(&track_order_by(&query.sort));
    append_pagination(&mut sql, &mut builder.params, query.limit, query.offset);

    Ok(SqlQuery {
        sql,
        params: builder.params,
    })
}

/// The audio file and length of every track matching `filter`; with
/// `in_albums`, only of those in an album (the tracks of the album groups).
pub fn track_files_query(filter: &TrackFilter, in_albums: bool) -> Result<SqlQuery, CatalogError> {
    let mut builder = SqlBuilder::default();
    let where_sql = builder.track_filter(filter, "tracks")?;
    let mut sql =
        String::from("SELECT tracks.blob_id, tracks.size, tracks.duration_seconds FROM tracks");
    if in_albums {
        sql.push_str(" JOIN albums ON albums.id = tracks.album_id");
    }

    if let Some(where_sql) = where_sql {
        sql.push_str(" WHERE ");
        sql.push_str(&where_sql);
    }

    Ok(SqlQuery {
        sql,
        params: builder.params,
    })
}

pub fn track_count_query(filter: TrackFilter) -> Result<SqlQuery, CatalogError> {
    let mut builder = SqlBuilder::default();
    let where_sql = builder.track_filter(&filter, "tracks")?;
    let mut sql = String::from("SELECT COUNT(*) FROM tracks");

    if let Some(where_sql) = where_sql {
        sql.push_str(" WHERE ");
        sql.push_str(&where_sql);
    }

    Ok(SqlQuery {
        sql,
        params: builder.params,
    })
}

/// The number of rows `album_groups_query` returns without pagination: the
/// albums with at least one track matching `filter`.
pub fn album_group_count_query(filter: &TrackFilter) -> Result<SqlQuery, CatalogError> {
    let mut builder = SqlBuilder::default();
    let where_sql = builder.track_filter(filter, "tracks")?;
    let mut sql = String::from(
        "SELECT COUNT(DISTINCT albums.id) FROM albums JOIN tracks ON tracks.album_id = albums.id",
    );

    if let Some(where_sql) = where_sql {
        sql.push_str(" WHERE ");
        sql.push_str(&where_sql);
    }

    Ok(SqlQuery {
        sql,
        params: builder.params,
    })
}

pub fn album_groups_query(
    filter: &TrackFilter,
    sort: &[AlbumSort],
    limit: Option<u32>,
    offset: Option<u32>,
) -> Result<SqlQuery, CatalogError> {
    let mut builder = SqlBuilder::default();
    let where_sql = builder.track_filter(filter, "tracks")?;
    let mut sql = String::from(
        r#"
        SELECT albums.id, albums.title, albums.artist_id, albums.artist, albums.year,
               albums.cover_art_blob_id, COUNT(tracks.id), SUM(tracks.duration_seconds)
        FROM albums
        JOIN tracks ON tracks.album_id = albums.id
        "#,
    );

    if let Some(where_sql) = where_sql {
        sql.push_str(" WHERE ");
        sql.push_str(&where_sql);
    }

    sql.push_str(" GROUP BY albums.id");
    sql.push_str(&album_order_by(sort));
    append_pagination(&mut sql, &mut builder.params, limit, offset);

    Ok(SqlQuery {
        sql,
        params: builder.params,
    })
}

/// The condition on the `artists` view for artists named on at least one
/// track that is on this device, as its artist or album artist.
pub fn local_artists_condition() -> &'static str {
    "EXISTS (SELECT 1 FROM tracks WHERE tracks.availability = 'local' \
     AND (tracks.artist = artists.name OR tracks.album_artist = artists.name))"
}

#[derive(Default)]
struct SqlBuilder {
    params: Vec<Value>,
}

impl SqlBuilder {
    fn track_filter(
        &mut self,
        filter: &TrackFilter,
        track_alias: &str,
    ) -> Result<Option<String>, CatalogError> {
        match filter {
            TrackFilter::All => Ok(None),
            TrackFilter::Id(id) => {
                self.params.push(Value::Text(id.0.clone()));
                Ok(Some(format!("{track_alias}.id = ?")))
            }
            TrackFilter::HasTag(tag_id) => {
                self.params.push(Value::Text(tag_id.0.clone()));
                Ok(Some(format!(
                    "{track_alias}.id IN (SELECT track_id FROM track_tags WHERE tag_id = ?)"
                )))
            }
            TrackFilter::HasAnyTag(tag_ids) => {
                if tag_ids.is_empty() {
                    return Ok(Some("0 = 1".to_owned()));
                }
                let placeholders = self.push_texts(tag_ids.iter().map(|tag_id| tag_id.0.clone()));
                Ok(Some(format!(
                    "{track_alias}.id IN (SELECT track_id FROM track_tags WHERE tag_id IN ({placeholders}))"
                )))
            }
            TrackFilter::HasAllTags(tag_ids) => {
                if tag_ids.is_empty() {
                    return Ok(None);
                }
                let placeholders = self.push_texts(tag_ids.iter().map(|tag_id| tag_id.0.clone()));
                self.params.push(Value::Integer(tag_ids.len() as i64));
                Ok(Some(format!(
                    "{track_alias}.id IN (
                        SELECT track_id
                        FROM track_tags
                        WHERE tag_id IN ({placeholders})
                        GROUP BY track_id
                        HAVING COUNT(DISTINCT tag_id) = ?
                    )"
                )))
            }
            TrackFilter::HasNoTags => Ok(Some(format!(
                "{track_alias}.id NOT IN (SELECT track_id FROM track_tags)"
            ))),
            TrackFilter::Album(album_id) => {
                self.params.push(Value::Text(album_id.0.clone()));
                Ok(Some(format!("{track_alias}.album_id = ?")))
            }
            TrackFilter::Artist(artist_id) => {
                self.params.push(Value::Text(artist_id.0.clone()));
                Ok(Some(format!("{track_alias}.artist_id = ?")))
            }
            TrackFilter::Text(text) => {
                let needle = format!("%{}%", text.trim().to_lowercase());
                self.params.push(Value::Text(needle.clone()));
                self.params.push(Value::Text(needle.clone()));
                self.params.push(Value::Text(needle));
                Ok(Some(format!(
                    "(lower({track_alias}.title) LIKE ? OR lower({track_alias}.artist) LIKE ? OR lower(COALESCE({track_alias}.album, '')) LIKE ?)"
                )))
            }
            TrackFilter::Local => Ok(Some(format!("{track_alias}.availability = 'local'"))),
            TrackFilter::And(filters) => self.boolean_filters(filters, "AND", track_alias),
            TrackFilter::Or(filters) => self.boolean_filters(filters, "OR", track_alias),
        }
    }

    fn boolean_filters(
        &mut self,
        filters: &[TrackFilter],
        op: &str,
        track_alias: &str,
    ) -> Result<Option<String>, CatalogError> {
        let mut parts = Vec::new();
        for filter in filters {
            if let Some(sql) = self.track_filter(filter, track_alias)? {
                parts.push(format!("({sql})"));
            }
        }

        if parts.is_empty() {
            Ok(None)
        } else {
            Ok(Some(parts.join(&format!(" {op} "))))
        }
    }

    fn push_texts(&mut self, values: impl IntoIterator<Item = String>) -> String {
        let mut placeholders = Vec::new();
        for value in values {
            self.params.push(Value::Text(value));
            placeholders.push("?");
        }
        placeholders.join(", ")
    }
}

fn track_order_by(sort: &[TrackSortOrder]) -> String {
    let mut fields = Vec::new();
    for sort in sort {
        let direction = if sort.ascending { "ASC" } else { "DESC" };
        match sort.sort {
            TrackSort::Title => fields.push(format!("tracks.title COLLATE NOCASE {direction}")),
            TrackSort::Album => fields.push(format!(
                "COALESCE(albums.title, tracks.album) COLLATE NOCASE {direction}"
            )),
            TrackSort::AlbumReleaseDate => {
                fields.push(format!("COALESCE(albums.year, tracks.year) {direction}"))
            }
            TrackSort::Artist => fields.push(format!("tracks.artist_sort {direction}")),
            TrackSort::Duration => fields.push(format!("tracks.duration_seconds {direction}")),
            TrackSort::TrackNumber => {
                fields.push(format!("tracks.disc_number {direction}"));
                fields.push(format!("tracks.track_number {direction}"));
            }
            TrackSort::RecentlyAdded => fields.push("tracks.created_at_ms DESC".to_owned()),
        }
    }

    if fields.is_empty() {
        fields.push("tracks.title COLLATE NOCASE ASC".to_owned());
    }
    fields.push("tracks.id ASC".to_owned());

    format!(" ORDER BY {}", fields.join(", "))
}

fn album_order_by(sort: &[AlbumSort]) -> String {
    let mut fields = Vec::new();
    for sort in sort {
        match sort {
            AlbumSort::Artist => fields.push("albums.artist_sort ASC"),
            AlbumSort::Year => fields.push("albums.year ASC"),
            AlbumSort::Title => fields.push("albums.title COLLATE NOCASE ASC"),
            AlbumSort::RecentlyAdded => fields.push("albums.created_at_ms DESC"),
        }
    }

    if fields.is_empty() {
        fields.push("albums.artist_sort ASC");
        fields.push("albums.year ASC");
        fields.push("albums.title COLLATE NOCASE ASC");
    }
    fields.push("albums.id ASC");

    format!(" ORDER BY {}", fields.join(", "))
}

fn append_pagination(
    sql: &mut String,
    params: &mut Vec<Value>,
    limit: Option<u32>,
    offset: Option<u32>,
) {
    if let Some(limit) = limit {
        sql.push_str(" LIMIT ?");
        params.push(Value::Integer(i64::from(limit)));
    }

    if let Some(offset) = offset {
        if limit.is_none() {
            sql.push_str(" LIMIT -1");
        }
        sql.push_str(" OFFSET ?");
        params.push(Value::Integer(i64::from(offset)));
    }
}
