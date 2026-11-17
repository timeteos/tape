use tape_core::{
    AlbumSort, AlbumSortOrder, TagId, TrackFilter, TrackQuery, TrackSort, TrackSortOrder,
};
use turso::Value;

use crate::CatalogError;

#[derive(Debug, Clone)]
pub struct SqlQuery {
    pub sql: String,
    pub params: Vec<Value>,
}

pub fn tracks_query(query: TrackQuery) -> Result<SqlQuery, CatalogError> {
    let mut builder = SqlBuilder::new();
    let from = tracks_from(&query, &mut builder.params)?;
    let where_sql = builder.track_filter(&query.filter, "tracks")?;
    let mut sql = format!(
        r#"
        SELECT tracks.id, tracks.blob_id, tracks.size, tracks.duration_seconds, tracks.title,
               tracks.artist_id, tracks.artist, tracks.album_id, tracks.album, tracks.album_artist,
               tracks.track_number, tracks.disc_number, tracks.year,
               tracks.cover_blob_id, tracks.cover_size,
               (SELECT COALESCE(SUM(listens), 0) FROM plays WHERE plays.track_id = tracks.id),
               tracks.artist_sort_name, tracks.album_artist_sort_name
        FROM {from}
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

/// Only the ids of the tracks a query matches, in its order.
pub fn track_ids_query(query: TrackQuery) -> Result<SqlQuery, CatalogError> {
    let mut builder = SqlBuilder::new();
    let from = tracks_from(&query, &mut builder.params)?;
    let where_sql = builder.track_filter(&query.filter, "tracks")?;
    let mut sql = format!("SELECT tracks.id FROM {from}");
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

/// The tracks as a list shows them. The cover is the track's own; the one of
/// its album, for a track without, is looked up for the rows returned
/// (`Catalog::album_covers`).
pub fn track_view_rows_query(query: TrackQuery) -> Result<SqlQuery, CatalogError> {
    let mut builder = SqlBuilder::new();
    let from = tracks_from(&query, &mut builder.params)?;
    let where_sql = builder.track_filter(&query.filter, "tracks")?;
    let mut sql = format!(
        r#"
        SELECT
            tracks.id,
            tracks.blob_id,
            tracks.size,
            tracks.title,
            tracks.artist_id,
            {artist_label},
            tracks.album_id,
            {album_label},
            tracks.cover_blob_id,
            tracks.cover_size,
            tracks.duration_seconds,
            tracks.track_number,
            tracks.disc_number,
            tracks.year
        FROM {from}
        "#,
        artist_label = crate::grouping::artist_label("tracks.artist"),
        album_label = crate::grouping::album_label("tracks.album"),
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

/// The audio file and length of every matching track. Every track belongs
/// to a browsing album, including the virtual unknown albums.
pub fn track_files_query(filter: &TrackFilter) -> Result<SqlQuery, CatalogError> {
    let mut builder = SqlBuilder::new();
    let where_sql = builder.track_filter(filter, "tracks")?;
    let mut sql = String::from(
        "SELECT tracks.blob_id, tracks.size, tracks.duration_seconds, \
         tracks.availability = 'local' FROM tracks",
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

pub fn track_count_query(filter: TrackFilter) -> Result<SqlQuery, CatalogError> {
    let mut builder = SqlBuilder::new();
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

/// The sections of a listing sorted by `order`, in its order, with their
/// number of tracks: the first character of the title, album or artist
/// sort key (NULL when there is none), or the year as text. Sections the
/// order does not keep apart (a letter and its capital after `upper`, two
/// that fold to one label) are adjacent: the caller merges them. Only for
/// those sorts.
pub fn track_sections_query(
    filter: &TrackFilter,
    order: TrackSortOrder,
) -> Result<SqlQuery, CatalogError> {
    let direction = if order.ascending { "ASC" } else { "DESC" };
    // The column and collation `track_order_by` sorts by.
    let (section, column, collation) = match order.sort {
        // `upper` is ASCII only, as `NOCASE` is: the letters it merges are
        // the ones the order does not tell apart.
        TrackSort::Title => (
            "upper(substr(tracks.title, 1, 1))",
            "tracks.title",
            "NOCASE",
        ),
        TrackSort::Album => (
            "upper(substr(tracks.album, 1, 1))",
            "tracks.album",
            "NOCASE",
        ),
        TrackSort::Artist => (
            "substr(tracks.artist_sort, 1, 1)",
            "tracks.artist_sort",
            "BINARY",
        ),
        TrackSort::Year => ("CAST(tracks.year AS TEXT)", "tracks.year", "BINARY"),
        _ => {
            return Err(CatalogError::InvalidInput(
                "sections only exist for the title, album, artist and year sorts".into(),
            ));
        }
    };
    let mut builder = SqlBuilder::new();
    let mut sql = format!("SELECT {section}, COUNT(*) FROM tracks");
    if let Some(where_sql) = builder.track_filter(filter, "tracks")? {
        sql.push_str(" WHERE ");
        sql.push_str(&where_sql);
    }
    sql.push_str(&format!(
        " GROUP BY 1 ORDER BY MIN({column} COLLATE {collation}) COLLATE {collation} {direction}"
    ));
    Ok(SqlQuery {
        sql,
        params: builder.params,
    })
}

/// The number of rows `album_groups_query` returns without pagination: the
/// albums with at least one track matching `filter`.
pub fn album_group_count_query(filter: &TrackFilter) -> Result<SqlQuery, CatalogError> {
    let mut builder = SqlBuilder::new();
    let where_sql = builder.track_filter(filter, "tracks")?;
    let Some(where_sql) = where_sql else {
        // Every track counts: every album does.
        return Ok(SqlQuery {
            sql: "SELECT COUNT(*) FROM albums".to_owned(),
            params: Vec::new(),
        });
    };
    let mut sql = String::from(
        "SELECT COUNT(DISTINCT albums.id) FROM albums JOIN tracks ON tracks.album_id = albums.id",
    );
    sql.push_str(" WHERE ");
    sql.push_str(&where_sql);

    Ok(SqlQuery {
        sql,
        params: builder.params,
    })
}

/// The album groups, without their covers (`Catalog::album_covers`).
pub fn album_groups_query(
    filter: &TrackFilter,
    sort: &[AlbumSortOrder],
    limit: Option<u32>,
    offset: Option<u32>,
) -> Result<SqlQuery, CatalogError> {
    let mut builder = SqlBuilder::new();
    let where_sql = builder.track_filter(filter, "tracks")?;
    let mut sql = match where_sql {
        // Every track counts: the view has the totals.
        None => String::from(
            r#"
            SELECT albums.id, albums.title, albums.artist_id, albums.artist, albums.year,
                   albums.tracks, albums.duration, albums.artist_sort
            FROM albums
            "#,
        ),
        Some(where_sql) => format!(
            r#"
            SELECT albums.id, albums.title, albums.artist_id, albums.artist, albums.year,
                   COUNT(tracks.id), SUM(tracks.duration_seconds), albums.artist_sort
            FROM albums
            JOIN tracks ON tracks.album_id = albums.id
            WHERE {where_sql}
            GROUP BY albums.id
            "#
        ),
    };
    sql.push_str(&album_order_by(sort));
    append_pagination(&mut sql, &mut builder.params, limit, offset);

    Ok(SqlQuery {
        sql,
        params: builder.params,
    })
}

/// The numbers of `CollectionFiles`, in its order, over `tracks` joined
/// with the files being downloaded ([`WITH_DOWNLOADING`]).
pub const FILES_COLUMNS: &str = "COUNT(*), \
     SUM(CASE WHEN tracks.availability = 'local' THEN 1 ELSE 0 END), \
     SUM(CASE WHEN downloading.blob_id IS NULL THEN 0 ELSE 1 END), \
     SUM(tracks.size), \
     SUM(CASE WHEN tracks.availability = 'local' THEN tracks.size ELSE 0 END)";

pub const WITH_DOWNLOADING: &str = "LEFT JOIN downloading ON downloading.blob_id = tracks.blob_id";

/// `select`, which reads `tracks` (and the tables it joins), over the tracks
/// matching `filter` and `conditions`.
pub fn tracks_where(
    select: &str,
    filter: &TrackFilter,
    conditions: &[&str],
) -> Result<SqlQuery, CatalogError> {
    let mut builder = SqlBuilder::new();
    let mut parts: Vec<String> = conditions.iter().map(|part| format!("({part})")).collect();
    if let Some(where_sql) = builder.track_filter(filter, "tracks")? {
        parts.push(format!("({where_sql})"));
    }
    let mut sql = select.to_owned();
    if !parts.is_empty() {
        sql.push_str(" WHERE ");
        sql.push_str(&parts.join(" AND "));
    }
    Ok(SqlQuery {
        sql,
        params: builder.params,
    })
}

/// Artists credited on a track matching this filter. Both constraints must
/// match the same track (in particular, tags combined with local availability).
/// `None` when the filter matches every track.
pub fn matching_artists_condition(filter: &TrackFilter) -> Result<Option<SqlQuery>, CatalogError> {
    let mut builder = SqlBuilder::new();
    Ok(builder
        .track_filter(filter, "tracks")?
        .map(|condition| SqlQuery {
            sql: format!(
                "EXISTS (SELECT 1 FROM tracks WHERE \
            (tracks.artist_id = artists.id OR tracks.album_artist_id = artists.id) AND ({condition}))",
            ),
            params: builder.params,
        }))
}

struct SqlBuilder {
    params: Vec<Value>,
}

impl SqlBuilder {
    fn new() -> Self {
        Self { params: Vec::new() }
    }

    fn track_filter(
        &mut self,
        filter: &TrackFilter,
        track_alias: &str,
    ) -> Result<Option<String>, CatalogError> {
        match filter {
            TrackFilter::All => Ok(None),
            TrackFilter::Ids(ids) => {
                if ids.is_empty() {
                    return Ok(Some("0 = 1".to_owned()));
                }
                let placeholders = self.push_texts(ids.iter().map(|id| id.0.clone()));
                Ok(Some(format!("{track_alias}.id IN ({placeholders})")))
            }
            TrackFilter::Files(blobs) => {
                if blobs.is_empty() {
                    return Ok(Some("0 = 1".to_owned()));
                }
                let placeholders = self.push_texts(blobs.iter().map(|blob| blob.to_text()));
                Ok(Some(format!("{track_alias}.blob_id IN ({placeholders})")))
            }
            TrackFilter::HasTag(tag_id) => {
                self.params.push(Value::Text(tag_id.0.clone()));
                Ok(Some(format!(
                    "{track_alias}.id IN (SELECT track_id FROM track_tag_associations WHERE tag_id = ?)"
                )))
            }
            TrackFilter::HasAnyTag(tag_ids) => {
                if tag_ids.is_empty() {
                    return Ok(Some("0 = 1".to_owned()));
                }
                let placeholders = self.push_texts(tag_ids.iter().map(|tag_id| tag_id.0.clone()));
                Ok(Some(format!(
                    "{track_alias}.id IN (SELECT track_id FROM track_tag_associations WHERE tag_id IN ({placeholders}))"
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
                        FROM track_tag_associations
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
            TrackSort::TagOrder => {
                fields.push(format!("tag_position.position {direction}"));
                fields.push(format!("tag_position.track_id {direction}"));
            }
            TrackSort::Title => fields.push(format!("tracks.title COLLATE NOCASE {direction}")),
            // An album's title is its tracks' `album`.
            TrackSort::Album => fields.push(format!("tracks.album COLLATE NOCASE {direction}")),
            TrackSort::Year => fields.push(format!("tracks.year {direction}")),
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
    if !sort.iter().any(|s| s.sort == TrackSort::TagOrder) {
        fields.push("tracks.id ASC".to_owned());
    }

    format!(" ORDER BY {}", fields.join(", "))
}

fn album_order_by(sort: &[AlbumSortOrder]) -> String {
    let mut fields = Vec::new();
    for sort in sort {
        let direction = if sort.ascending { "ASC" } else { "DESC" };
        let column = match sort.sort {
            AlbumSort::Artist => "albums.artist_sort",
            AlbumSort::Year => "albums.year",
            AlbumSort::Title => "albums.title COLLATE NOCASE",
            AlbumSort::RecentlyAdded => "albums.created_at_ms",
        };
        fields.push(format!("{column} {direction}"));
    }

    if fields.is_empty() {
        fields.push("albums.artist_sort ASC".to_owned());
        fields.push("albums.year ASC".to_owned());
        fields.push("albums.title COLLATE NOCASE ASC".to_owned());
    }
    fields.push("albums.id ASC".to_owned());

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
/// What a track query reads: `tracks`, joined to the positions of the
/// filter's tag when sorted by `TagOrder` (ADR 0001, "Positions in a tag").
/// Called before the filter, as its parameter comes first.
fn tracks_from(query: &TrackQuery, params: &mut Vec<Value>) -> Result<&'static str, CatalogError> {
    if !query.sort.iter().any(|s| s.sort == TrackSort::TagOrder) {
        return Ok("tracks");
    }
    // The tag: the one `HasTag` the filter requires, alone or in `And`s
    // (playback narrows a listing's filter by wrapping it).
    fn required_tags<'a>(filter: &'a TrackFilter, tags: &mut Vec<&'a TagId>) {
        match filter {
            TrackFilter::HasTag(tag) => tags.push(tag),
            TrackFilter::And(filters) => filters.iter().for_each(|f| required_tags(f, tags)),
            _ => {}
        }
    }
    let mut tags = Vec::new();
    required_tags(&query.filter, &mut tags);
    let [tag] = tags[..] else {
        return Err(CatalogError::InvalidInput(
            "TagOrder requires exactly one HasTag filter, alone or in And".into(),
        ));
    };
    params.push(Value::Text(tag.0.clone()));
    Ok("track_tag_positions tag_position \
        JOIN tracks ON tracks.id = tag_position.track_id AND tag_position.tag_id = ?")
}
