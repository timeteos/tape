use tape_core::{AlbumSort, TagId, TrackFilter, TrackQuery, TrackSort, TrackSortOrder};
use turso::Value;

use crate::CatalogError;

#[derive(Debug, Clone)]
pub struct SqlQuery {
    pub sql: String,
    pub params: Vec<Value>,
}

// Real artist IDs start with `artist:`; these virtual identities cannot collide.
pub fn blank_name(name: &str) -> String {
    format!("trim({name}, ' ' || char(9) || char(10) || char(13)) = ''")
}

pub fn artist_key(name: &str) -> String {
    format!(
        "CASE WHEN {} THEN 'unknown-artist' ELSE 'artist:' || {name} END",
        blank_name(name)
    )
}

// Real album IDs contain a NUL; virtual IDs use hex-encoded names.
pub fn album_key(alias: &str) -> String {
    let credit = format!("COALESCE({alias}.album_artist, {alias}.artist)");
    let artist = artist_key(&credit);
    let blank = blank_name(&credit);
    let blank_album = blank_name(&format!("{alias}.album"));
    format!(
        "CASE WHEN {alias}.album IS NULL OR {blank_album} THEN 'unknown-album:' || hex({artist}) WHEN {blank} THEN 'unknown-artist-album:' || hex({alias}.album) ELSE {alias}.album_id END"
    )
}

pub fn albums_cte() -> String {
    let key = album_key("tracks");
    let credit = "COALESCE(album_artist, artist)";
    let artist = artist_key(credit);
    let blank = blank_name(credit);
    let blank_view_artist = blank_name("artist");
    let blank_album = blank_name("album");
    let blank_title = blank_name("title");
    format!(
        "WITH browsing_albums AS (SELECT * FROM albums WHERE NOT ({blank_title}) AND NOT ({blank_view_artist}) UNION ALL \
        SELECT {key}, CASE WHEN album IS NULL OR {blank_album} THEN 'Unknown album' ELSE album END, {artist}, \
        CASE WHEN {blank} THEN 'Unknown artist' ELSE {credit} END, \
        MIN(COALESCE(album_artist_sort, artist_sort)), MIN(year), MIN(created_at_ms), COUNT(*), SUM(duration_seconds) \
        FROM tracks WHERE album IS NULL OR {blank_album} OR {blank} GROUP BY {key}) "
    )
}

pub fn artists_source() -> String {
    let key = artist_key("name");
    let blank = blank_name("name");
    format!(
        "(SELECT {key} AS id, CASE WHEN {blank} THEN 'Unknown artist' ELSE name END AS name, MIN(sort_name) AS sort_name FROM artists GROUP BY {key}) AS artists"
    )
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
               tracks.cover_blob_id, tracks.cover_size, tracks.listen_count, tracks.listening_seconds,
               tracks.artist_sort, tracks.album_artist_sort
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
            {artist_key},
            CASE WHEN {blank_artist} THEN 'Unknown artist' ELSE tracks.artist END,
            {album_key},
            CASE WHEN tracks.album IS NULL OR {blank_album} THEN 'Unknown album' ELSE tracks.album END,
            tracks.cover_blob_id,
            tracks.cover_size,
            tracks.duration_seconds
        FROM {from}
        "#,
        album_key = album_key("tracks"),
        artist_key = artist_key("tracks.artist"),
        blank_artist = blank_name("tracks.artist"),
        blank_album = blank_name("tracks.album"),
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

/// The number of rows `album_groups_query` returns without pagination: the
/// albums with at least one track matching `filter`.
pub fn album_group_count_query(filter: &TrackFilter) -> Result<SqlQuery, CatalogError> {
    let mut builder = SqlBuilder::new();
    let where_sql = builder.track_filter(filter, "tracks")?;
    let Some(where_sql) = where_sql else {
        // Every track counts: every album does.
        return Ok(SqlQuery {
            sql: format!("{}SELECT COUNT(*) FROM browsing_albums", albums_cte()),
            params: Vec::new(),
        });
    };
    let mut sql = String::from(
        "SELECT COUNT(DISTINCT albums.id) FROM browsing_albums AS albums JOIN tracks ON ",
    );
    sql.push_str(&format!("{} = albums.id", album_key("tracks")));
    sql.push_str(" WHERE ");
    sql.push_str(&where_sql);

    Ok(SqlQuery {
        sql: format!("{}{sql}", albums_cte()),
        params: builder.params,
    })
}

/// The album groups, without their covers (`Catalog::album_covers`).
pub fn album_groups_query(
    filter: &TrackFilter,
    sort: &[AlbumSort],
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
                   albums.tracks, albums.duration
            FROM browsing_albums AS albums
            "#,
        ),
        Some(where_sql) => format!(
            r#"
            SELECT albums.id, albums.title, albums.artist_id, albums.artist, albums.year,
                   COUNT(tracks.id), SUM(tracks.duration_seconds)
            FROM browsing_albums AS albums
            JOIN tracks ON {album_key} = albums.id
            WHERE {where_sql}
            GROUP BY albums.id
            "#,
            album_key = album_key("tracks")
        ),
    };
    sql.push_str(&album_order_by(sort));
    append_pagination(&mut sql, &mut builder.params, limit, offset);

    Ok(SqlQuery {
        sql: format!("{}{sql}", albums_cte()),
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
            ({track_artist} = artists.id OR {album_artist} = artists.id) AND ({condition}))",
                track_artist = artist_key("tracks.artist"),
                album_artist = artist_key("tracks.album_artist"),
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
                Ok(Some(format!("{} = ?", album_key(track_alias))))
            }
            TrackFilter::Artist(artist_id) => {
                self.params.push(Value::Text(artist_id.0.clone()));
                Ok(Some(format!(
                    "{} = ?",
                    artist_key(&format!("{track_alias}.artist"))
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
