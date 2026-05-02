use libsql::Value;
use tape_core::{AlbumSort, TrackFilter, TrackQuery, TrackSort};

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
        SELECT id, blob_id, file_path, title, artist_id, artist_name, album_id, album_title,
               track_number, disc_number, duration_seconds, release_year, cover_art_blob_id,
               source_kind, source_payload, listen_count, listening_seconds
        FROM tracks
        "#,
    );

    if let Some(where_sql) = where_sql {
        sql.push_str(" WHERE ");
        sql.push_str(&where_sql);
    }

    sql.push_str(&track_order_by(&query.sort, query.sort_ascending));
    append_pagination(&mut sql, &mut builder.params, query.limit, query.offset);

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
        SELECT albums.id, albums.title, artists.id, artists.name, albums.year,
               albums.cover_art_blob_id, COUNT(tracks.id), SUM(tracks.duration_seconds)
        FROM albums
        LEFT JOIN artists ON artists.id = albums.artist_id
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
                    "(lower({track_alias}.title) LIKE ? OR lower({track_alias}.artist_name) LIKE ? OR lower(COALESCE({track_alias}.album_title, '')) LIKE ?)"
                )))
            }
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

fn track_order_by(sort: &[TrackSort], ascending: bool) -> String {
    let mut fields = Vec::new();
    let direction = if ascending { "ASC" } else { "DESC" };
    for sort in sort {
        match sort {
            TrackSort::Title => fields.push(format!("tracks.title COLLATE NOCASE {direction}")),
            TrackSort::Album => {
                fields.push(format!("tracks.album_title COLLATE NOCASE {direction}"))
            }
            TrackSort::Artist => {
                fields.push(format!("tracks.artist_name COLLATE NOCASE {direction}"))
            }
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
            AlbumSort::Artist => fields.push("artists.sort_name COLLATE NOCASE ASC"),
            AlbumSort::Year => fields.push("albums.year ASC"),
            AlbumSort::Title => fields.push("albums.title COLLATE NOCASE ASC"),
            AlbumSort::RecentlyAdded => fields.push("albums.created_at_ms DESC"),
        }
    }

    if fields.is_empty() {
        fields.push("artists.sort_name COLLATE NOCASE ASC");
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
