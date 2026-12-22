use tape_core::{
    AlbumSort, AlbumSortOrder, TagId, TrackFilter, TrackQuery, TrackSort, TrackSortOrder,
};
use turso::Value;

use crate::{CatalogError, SortValue};

#[derive(Debug, Clone)]
pub struct SqlQuery {
    pub sql: String,
    pub params: Vec<Value>,
    /// True only when the SQL text comes from a small, bounded set of fixed
    /// shapes (no variable-length `IN (...)` lists or arbitrary filter trees),
    /// so caching the prepared statement on pooled connections stays bounded.
    pub cacheable: bool,
}

/// Whether `filter` compiles to one of the small fixed set of listing filter
/// shapes safe to cache with `prepare_cached`.
pub(crate) fn is_cacheable_filter(filter: &TrackFilter) -> bool {
    match filter {
        TrackFilter::All | TrackFilter::Local | TrackFilter::HasNoTags | TrackFilter::HasTag(_) => {
            true
        }
        TrackFilter::Albums(ids) => ids.len() == 1,
        TrackFilter::And(filters) => {
            filters.len() <= 2
                && filters.iter().all(|f| {
                    matches!(
                        f,
                        TrackFilter::All
                            | TrackFilter::Local
                            | TrackFilter::HasTag(_)
                            | TrackFilter::HasNoTags
                    )
                })
        }
        _ => false,
    }
}

pub fn tracks_query(query: TrackQuery) -> Result<SqlQuery, CatalogError> {
    let mut builder = SqlBuilder::new();
    let from = tracks_from(&query.filter, &query.sort, &mut builder)?;
    let mut sql = format!(
        r#"
        SELECT tracks.id, tracks.blob_id, tracks.size, tracks.duration_seconds, tracks.title,
               tracks.album_id, tracks.album, tracks.album_artist,
               tracks.track_number, tracks.disc_number, tracks.year,
               tracks.cover_blob_id, tracks.cover_size,
               tracks.listens,
               tracks.album_artist_sort_name,
               tracks.lyrics, tracks.timed_lyrics, tracks.loudness,
               tracks.elo, tracks.elo_duels,
               {artists}
        FROM {from}
        "#,
        artists = crate::util::track_artist_columns("tracks"),
    );
    sql.push_str(&format!(" ORDER BY {}", track_order_fields(&query.sort)));
    append_pagination(&mut sql, &mut builder.params, query.limit, query.offset);

    let cacheable = is_cacheable_filter(&query.filter) && query.sort.len() <= 4;
    Ok(SqlQuery {
        sql,
        params: builder.params,
        cacheable,
    })
}

/// Only the ids of the tracks a query matches, in its order.
pub fn track_ids_query(query: TrackQuery) -> Result<SqlQuery, CatalogError> {
    let mut builder = SqlBuilder::new();
    let from = tracks_from(&query.filter, &query.sort, &mut builder)?;
    let mut sql = format!("SELECT tracks.id FROM {from}");
    sql.push_str(&format!(" ORDER BY {}", track_order_fields(&query.sort)));
    append_pagination(&mut sql, &mut builder.params, query.limit, query.offset);
    let cacheable = is_cacheable_filter(&query.filter) && query.sort.len() <= 4;
    Ok(SqlQuery {
        sql,
        params: builder.params,
        cacheable,
    })
}

/// The tracks as a list shows them. The cover is the track's own; the one of
/// its album, for a track without, is looked up for the rows returned
/// (`Catalog::album_covers`).
pub fn track_view_rows_query(query: TrackQuery) -> Result<SqlQuery, CatalogError> {
    let mut builder = SqlBuilder::new();
    let from = tracks_from(&query.filter, &query.sort, &mut builder)?;
    let mut sql = format!(
        r#"
        SELECT
            tracks.id,
            tracks.blob_id,
            tracks.size,
            tracks.title,
            {credit_id},
            {artist_label},
            tracks.album_id,
            {album_label},
            tracks.cover_blob_id,
            tracks.cover_size,
            tracks.duration_seconds,
            tracks.track_number,
            tracks.disc_number,
            {year_column},
            tracks.listens,
            tracks.elo,
            tracks.elo_duels,
            {artists}
        FROM {from}
        "#,
        artists = crate::util::track_artist_columns("tracks"),
        credit_id = crate::grouping::CREDIT_ID,
        artist_label = crate::grouping::artist_label(crate::grouping::CREDIT),
        album_label = crate::grouping::album_label("tracks.album"),
        year_column = match TrackSort::year_column(&query.sort) {
            TrackSort::AlbumYear => "tracks.album_year",
            _ => "tracks.year",
        },
    );
    sql.push_str(&format!(" ORDER BY {}", track_order_fields(&query.sort)));
    append_pagination(&mut sql, &mut builder.params, query.limit, query.offset);

    let cacheable = is_cacheable_filter(&query.filter) && query.sort.len() <= 4;
    Ok(SqlQuery {
        sql,
        params: builder.params,
        cacheable,
    })
}

pub fn listing_totals_query(filter: &TrackFilter) -> Result<SqlQuery, CatalogError> {
    if *filter == TrackFilter::All {
        return Ok(SqlQuery {
            sql: "SELECT COALESCE(SUM(duration), 0), COALESCE(SUM(local_bytes), 0) FROM albums"
                .into(),
            params: Vec::new(),
            cacheable: true,
        });
    }
    track_aggregate(
        "COALESCE(SUM(duration_seconds), 0), COALESCE(SUM(CASE WHEN on_device = 1 THEN size END), 0)",
        filter,
    )
}

/// Track count, total duration and local bytes in one pass.
pub fn track_listing_summary_query(filter: &TrackFilter) -> Result<SqlQuery, CatalogError> {
    if *filter == TrackFilter::All {
        return Ok(SqlQuery {
            sql: "SELECT COALESCE(SUM(tracks), 0), COALESCE(SUM(duration), 0), COALESCE(SUM(local_bytes), 0) FROM albums"
                .into(),
            params: Vec::new(),
            cacheable: true,
        });
    }
    track_aggregate(
        "COUNT(*), COALESCE(SUM(duration_seconds), 0), COALESCE(SUM(CASE WHEN on_device = 1 THEN size END), 0)",
        filter,
    )
}

/// Album count, total duration and local bytes in one pass.
pub fn album_listing_summary_query(filter: &TrackFilter) -> Result<SqlQuery, CatalogError> {
    if *filter == TrackFilter::All {
        return Ok(SqlQuery {
            sql: "SELECT COUNT(*), COALESCE(SUM(duration), 0), COALESCE(SUM(local_bytes), 0) FROM albums"
                .into(),
            params: Vec::new(),
            cacheable: true,
        });
    }
    track_aggregate(
        "COUNT(DISTINCT tracks.album_id), COALESCE(SUM(duration_seconds), 0), COALESCE(SUM(CASE WHEN on_device = 1 THEN size END), 0)",
        filter,
    )
}

pub fn track_count_query(filter: TrackFilter) -> Result<SqlQuery, CatalogError> {
    match filter {
        TrackFilter::All => Ok(SqlQuery {
            sql: "SELECT COALESCE(SUM(tracks), 0) FROM albums".into(),
            params: Vec::new(),
            cacheable: true,
        }),
        TrackFilter::HasTag(tag) => Ok(SqlQuery {
            sql: "SELECT COUNT(DISTINCT track_id) FROM track_tag_associations WHERE tag_id = ?"
                .into(),
            params: vec![Value::Text(tag.0)],
            cacheable: true,
        }),
        filter => track_aggregate("COUNT(*)", &filter),
    }
}

fn track_aggregate(columns: &str, filter: &TrackFilter) -> Result<SqlQuery, CatalogError> {
    let mut builder = SqlBuilder::new();
    let from = tracks_from(filter, &[], &mut builder)?;
    Ok(SqlQuery {
        sql: format!("SELECT {columns} FROM {from}"),
        params: builder.params,
        cacheable: is_cacheable_filter(filter),
    })
}

/// Associations refer to live tracks, with one row per adding device.
fn tag_membership(filter: &TrackFilter, builder: &mut SqlBuilder) -> Option<String> {
    let (tags, all) = match filter {
        TrackFilter::HasTag(tag) => (std::slice::from_ref(tag), false),
        TrackFilter::HasAnyTag(tags) if !tags.is_empty() => (tags.as_slice(), false),
        TrackFilter::HasAllTags(tags) if !tags.is_empty() => (tags.as_slice(), true),
        _ => return None,
    };
    let placeholders = builder.push_texts(tags.iter().map(|tag| tag.0.clone()));
    let source = format!("FROM track_tag_associations WHERE tag_id IN ({placeholders})");
    if all {
        builder.params.push(Value::Integer(tags.len() as i64));
        Some(format!(
            "SELECT track_id {source} GROUP BY track_id HAVING COUNT(DISTINCT tag_id) = ?"
        ))
    } else {
        Some(format!("SELECT DISTINCT track_id {source}"))
    }
}

/// The number of rows `album_groups_query` returns without pagination: the
/// albums with at least one track matching `filter`.
pub fn album_group_count_query(filter: &TrackFilter) -> Result<SqlQuery, CatalogError> {
    if *filter == TrackFilter::All {
        return Ok(SqlQuery {
            sql: "SELECT COUNT(*) FROM albums".to_owned(),
            params: Vec::new(),
            cacheable: true,
        });
    }
    track_aggregate("COUNT(DISTINCT tracks.album_id)", filter)
}

/// The columns `Catalog::album_group_from_row` reads, of the `albums` view
/// when every track counts.
pub const ALBUM_GROUP_COLUMNS: &str = "SELECT albums.id, albums.title, albums.artist_id, \
     albums.artist, albums.year, albums.tracks, albums.duration, albums.artist_sort";

/// The album groups, without their covers (`Catalog::album_covers`).
pub fn album_groups_query(
    filter: &TrackFilter,
    sort: &[AlbumSortOrder],
    limit: Option<u32>,
    offset: Option<u32>,
) -> Result<SqlQuery, CatalogError> {
    album_groups_sql(filter, sort, limit, offset, false)
}

/// The album groups together with each album's materialized file totals
/// (`albums.tracks, albums.local_tracks, albums.bytes, albums.local_bytes`).
pub fn album_groups_with_files_query(
    filter: &TrackFilter,
    sort: &[AlbumSortOrder],
    limit: Option<u32>,
    offset: Option<u32>,
) -> Result<SqlQuery, CatalogError> {
    album_groups_sql(filter, sort, limit, offset, true)
}

fn album_groups_sql(
    filter: &TrackFilter,
    sort: &[AlbumSortOrder],
    limit: Option<u32>,
    offset: Option<u32>,
    include_files: bool,
) -> Result<SqlQuery, CatalogError> {
    let mut builder = SqlBuilder::new();
    let where_sql = builder.track_filter(filter, "tracks")?;
    let file_cols = if include_files {
        ", albums.tracks, albums.local_tracks, albums.bytes, albums.local_bytes"
    } else {
        ""
    };
    let mut sql = match where_sql {
        // Every track counts: the view has the totals.
        None => format!("{ALBUM_GROUP_COLUMNS}{file_cols} FROM albums"),
        Some(where_sql) => format!(
            r#"
            SELECT albums.id, albums.title, albums.artist_id, albums.artist, albums.year,
                   COUNT(tracks.id), SUM(tracks.duration_seconds), albums.artist_sort{file_cols}
            FROM albums
            JOIN tracks ON tracks.album_id = albums.id
            WHERE {where_sql}
            GROUP BY albums.id
            "#
        ),
    };
    sql.push_str(&format!(" ORDER BY {}", album_order_fields(sort)));
    append_pagination(&mut sql, &mut builder.params, limit, offset);

    Ok(SqlQuery {
        sql,
        params: builder.params,
        cacheable: is_cacheable_filter(filter) && sort.len() <= 3,
    })
}

/// The fields of the `ORDER BY` of the artists listing.
pub const ARTIST_ORDER_FIELDS: &str = "sort_name ASC, id ASC";

/// The number of artists a listing has: those named on a track matching
/// `filter`.
pub fn artist_count_query(filter: &TrackFilter) -> Result<SqlQuery, CatalogError> {
    let mut sql = String::from("SELECT COUNT(*) FROM artists");
    let mut params = Vec::new();
    if let Some(matching) = matching_artists_condition(filter)? {
        sql.push_str(" WHERE ");
        sql.push_str(&matching.sql);
        params = matching.params;
    }
    Ok(SqlQuery {
        sql,
        params,
        cacheable: is_cacheable_filter(filter),
    })
}

/// Sample row IDs and labels in the listing's order. Use zero-based ranks
/// so a tick and its preloaded viewport share the ordinary window's indices.
fn rail_query(
    value: &str,
    id: &str,
    from_where: &str,
    order_fields: &str,
    mut params: Vec<Value>,
    sample: crate::RailSampling,
    cacheable: bool,
) -> SqlQuery {
    let predicate = rail_sample_predicate("rank", sample, &mut params);
    SqlQuery {
        sql: format!(
            "SELECT value, id, rank FROM (SELECT {value} AS value, {id} AS id, \
             row_number() OVER (ORDER BY {order_fields}) - 1 AS rank FROM {from_where}) \
             WHERE {predicate} ORDER BY rank"
        ),
        params,
        cacheable,
    }
}

fn rail_sample_predicate(
    rank: &str,
    sample: crate::RailSampling,
    params: &mut Vec<Value>,
) -> String {
    let step = sample.step.max(1);
    let next_tick = step.saturating_sub(sample.before);
    let after = sample.after.max(1);
    let tail = sample.tail_start;
    params.push(Value::Integer(step as i64));
    params.push(Value::Integer(after as i64));
    params.push(Value::Integer(step as i64));
    params.push(Value::Integer(next_tick as i64));
    params.push(Value::Integer(tail));
    format!("{rank} % ? < ? OR {rank} % ? >= ? OR {rank} >= ?")
}

/// How a rail query's integer values become ticks; text values are
/// ticks as they are.
pub type TickNumber = fn(i64) -> SortValue;

fn year(value: i64) -> SortValue {
    SortValue::Year(value.max(0) as u32)
}

fn seconds(value: i64) -> SortValue {
    SortValue::Seconds(value.max(0) as u32)
}

fn count(value: i64) -> SortValue {
    SortValue::Count(value.max(0) as u64)
}

fn bytes(value: i64) -> SortValue {
    SortValue::Bytes(value.max(0) as u64)
}

/// A text key's columns hold text: a number there is shown as written.
fn text(value: i64) -> SortValue {
    SortValue::Text(value.to_string())
}

/// The rail of the tracks listing: the first sort key's value (`NULL` for
/// the keys that have none).
pub fn track_rail_query(
    filter: &TrackFilter,
    sort: &[TrackSortOrder],
    sample: crate::RailSampling,
) -> Result<(SqlQuery, TickNumber), CatalogError> {
    let mut builder = SqlBuilder::new();
    let from = tracks_from(filter, sort, &mut builder)?;
    let artist_label = crate::grouping::artist_label(crate::grouping::CREDIT);
    let album_label = crate::grouping::album_label("tracks.album");
    let (value, number): (&str, TickNumber) =
        match sort.first().map_or(TrackSort::Title, |order| order.sort) {
            TrackSort::Title => ("tracks.title", text),
            TrackSort::Album => (&album_label, text),
            TrackSort::Artist => (&artist_label, text),
            TrackSort::Year => ("tracks.year", year),
            TrackSort::AlbumYear => ("tracks.album_year", year),
            TrackSort::Duration => ("tracks.duration_seconds", seconds),
            TrackSort::Listens => ("tracks.listens", count),
            TrackSort::Elo => ("tracks.elo", count),
            TrackSort::Size => ("tracks.size", bytes),
            TrackSort::TrackNumber | TrackSort::TagOrder => ("NULL", text),
        };
    let order = track_order_fields(sort);
    // The All Tracks default index covers ID and order, but the rail shows
    // the artist's display name. Fetch it only for the sampled rows.
    let default_sort = [
        TrackSort::Artist,
        TrackSort::AlbumYear,
        TrackSort::Album,
        TrackSort::TrackNumber,
    ];
    let late_lookup = *filter == TrackFilter::All
        && sample.step > 1
        && sort
            .iter()
            .copied()
            .eq(default_sort.map(|sort| TrackSortOrder::new(sort, true)));
    let cacheable = is_cacheable_filter(filter) && sort.len() <= 4;
    let sql = if late_lookup {
        let predicate = rail_sample_predicate("r.rank", sample, &mut builder.params);
        SqlQuery {
            sql: format!(
                "SELECT {value}, r.id, r.rank FROM
                   (SELECT id, row_number() OVER (ORDER BY {order}) - 1 AS rank FROM {from}) AS r
                 CROSS JOIN tracks ON r.id = tracks.id WHERE {predicate} ORDER BY r.rank"
            ),
            params: builder.params,
            cacheable,
        }
    } else {
        rail_query(
            value,
            "tracks.id",
            &from,
            &order,
            builder.params,
            sample,
            cacheable,
        )
    };
    Ok((sql, number))
}

/// The rail of the albums listing: the first sort key's value.
pub fn album_rail_query(
    filter: &TrackFilter,
    sort: &[AlbumSortOrder],
    sample: crate::RailSampling,
) -> Result<(SqlQuery, TickNumber), CatalogError> {
    let mut builder = SqlBuilder::new();
    let from_where = match builder.track_filter(filter, "tracks")? {
        None => "albums".to_owned(),
        Some(where_sql) => format!(
            "albums JOIN tracks ON tracks.album_id = albums.id WHERE {where_sql} \
             GROUP BY albums.id"
        ),
    };
    let (value, number): (&str, TickNumber) =
        match sort.first().map_or(AlbumSort::Artist, |order| order.sort) {
            AlbumSort::Artist | AlbumSort::ArtistName => ("albums.artist", text),
            AlbumSort::Title => ("albums.title", text),
            AlbumSort::Year => ("albums.year", year),
        };
    let order = album_order_fields(sort);
    let cacheable = is_cacheable_filter(filter) && sort.len() <= 3;
    Ok((
        rail_query(
            value,
            "albums.id",
            &from_where,
            &order,
            builder.params,
            sample,
            cacheable,
        ),
        number,
    ))
}

/// The rail of the artists listing: the artist's name.
pub fn artist_rail_query(
    filter: &TrackFilter,
    sample: crate::RailSampling,
) -> Result<(SqlQuery, TickNumber), CatalogError> {
    let mut from_where = String::from("artists");
    let mut params = Vec::new();
    if let Some(matching) = matching_artists_condition(filter)? {
        from_where.push_str(" WHERE ");
        from_where.push_str(&matching.sql);
        params = matching.params;
    }
    let query = rail_query(
        "name",
        "id",
        &from_where,
        ARTIST_ORDER_FIELDS,
        params,
        sample,
        is_cacheable_filter(filter),
    );
    Ok((query, text))
}

/// The numbers of `CollectionFiles`, in its order, over `tracks` joined
/// with the files being downloaded ([`WITH_DOWNLOADING`]).
pub const FILES_COLUMNS: &str = "COUNT(*), \
     SUM(tracks.on_device), \
     SUM(CASE WHEN downloading.blob_id IS NULL THEN 0 ELSE 1 END), \
     SUM(CASE WHEN downloading.blob_id IS NULL AND pending_downloads.blob_id IS NOT NULL THEN 1 ELSE 0 END), \
     SUM(tracks.size), \
     SUM(CASE WHEN tracks.on_device = 1 THEN tracks.size ELSE 0 END)";

pub const WITH_DOWNLOADING: &str = "LEFT JOIN downloading ON downloading.blob_id = tracks.blob_id \
     LEFT JOIN pending_downloads ON pending_downloads.blob_id = tracks.blob_id";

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
        cacheable: false,
    })
}

/// Artists credited on a track matching this filter. Both constraints must
/// match the same track (in particular, tags combined with local availability).
/// `None` when the filter matches every track.
pub fn matching_artists_condition(filter: &TrackFilter) -> Result<Option<SqlQuery>, CatalogError> {
    let mut builder = SqlBuilder::new();
    let cacheable = is_cacheable_filter(filter);
    Ok(builder
        .track_filter(filter, "tracks")?
        .map(|condition| SqlQuery {
            sql: format!(
                "EXISTS (SELECT 1 FROM tracks WHERE \
            ({names_it} OR tracks.album_artist_id = artists.id) AND ({condition}))",
                names_it = crate::grouping::names_artist_eq("tracks", "artists.id"),
            ),
            params: builder.params,
            cacheable,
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
            TrackFilter::HasTag(_) | TrackFilter::HasAnyTag(_) | TrackFilter::HasAllTags(_) => {
                let members = tag_membership(filter, self);
                Ok(match members {
                    Some(members) => Some(format!("{track_alias}.id IN ({members})")),
                    None if matches!(filter, TrackFilter::HasAnyTag(_)) => Some("0 = 1".to_owned()),
                    None => None,
                })
            }
            TrackFilter::HasNoTags => Ok(Some(format!(
                "NOT EXISTS (SELECT 1 FROM track_tag_associations WHERE track_id = {track_alias}.id)"
            ))),
            TrackFilter::Albums(ids) if let [id] = ids.as_slice() => {
                self.params.push(Value::Text(id.0.clone()));
                Ok(Some(format!("{track_alias}.album_id = ?")))
            }
            TrackFilter::Albums(ids) => {
                if ids.is_empty() {
                    return Ok(Some("0 = 1".to_owned()));
                }
                let placeholders = self.push_texts(ids.iter().map(|id| id.0.clone()));
                Ok(Some(format!("{track_alias}.album_id IN ({placeholders})")))
            }
            TrackFilter::Artists(ids) => {
                if ids.is_empty() {
                    return Ok(Some("0 = 1".to_owned()));
                }
                // One `artist_id_n IN (…)` per slot (not `? IN (artist_id_1,
                // …)`, which scans the table): see `grouping::names_artist`.
                Ok(Some(crate::grouping::names_artist(track_alias, || {
                    self.push_texts(ids.iter().map(|id| id.0.clone()))
                })))
            }
            TrackFilter::AlbumArtists(ids) => {
                if ids.is_empty() {
                    return Ok(Some("0 = 1".to_owned()));
                }
                let placeholders = self.push_texts(ids.iter().map(|id| id.0.clone()));
                Ok(Some(format!(
                    "{track_alias}.album_artist_id IN ({placeholders})"
                )))
            }
            TrackFilter::AlbumCredits(ids) => {
                if ids.is_empty() {
                    return Ok(Some("0 = 1".to_owned()));
                }
                let album_artists = self.push_texts(ids.iter().map(|id| id.0.clone()));
                let first_artists = self.push_texts(ids.iter().map(|id| id.0.clone()));
                Ok(Some(format!(
                    "({track_alias}.album_artist_id IN ({album_artists}) OR ({track_alias}.album_artist_id IS NULL AND {track_alias}.artist_id_1 IN ({first_artists})))"
                )))
            }
            TrackFilter::Local => Ok(Some(format!("{track_alias}.on_device = 1"))),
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
        let start = self.params.len();
        let mut parts = Vec::new();
        for filter in filters {
            match self.track_filter(filter, track_alias)? {
                Some(sql) => parts.push(format!("({sql})")),
                // An unrestricted alternative matches every track.
                None if op == "OR" => {
                    self.params.truncate(start);
                    return Ok(None);
                }
                None => {}
            }
        }

        if filters.is_empty() && op == "OR" {
            // No alternative matches nothing; no condition matches all.
            Ok(Some("0 = 1".to_owned()))
        } else if parts.is_empty() {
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

/// The fields of the `ORDER BY` of a track listing.
fn track_order_fields(sort: &[TrackSortOrder]) -> String {
    let mut fields = Vec::new();
    let mut album_direction = None;
    for sort in sort {
        let direction = if sort.ascending { "ASC" } else { "DESC" };
        match sort.sort {
            TrackSort::TagOrder => {
                fields.push(format!("tag_position.position {direction}"));
                fields.push(format!("tag_position.track_id {direction}"));
                // `(tag_id, track_id)` is unique in `track_tag_positions`, so
                // later sort keys can never break a tie. Stopping here keeps
                // `ORDER BY` aligned with `idx_track_tag_positions_order`.
                break;
            }
            TrackSort::Title => fields.push(format!("tracks.title COLLATE NOCASE {direction}")),
            // An album's title is its tracks' `album`.
            TrackSort::Album => {
                album_direction = Some(direction);
                fields.push(format!("tracks.album COLLATE NOCASE {direction}"));
            }
            TrackSort::Year => fields.push(format!("tracks.year {direction}")),
            TrackSort::AlbumYear => fields.push(format!("tracks.album_year {direction}")),
            TrackSort::Artist => fields.push(format!("tracks.credit_sort {direction}")),
            TrackSort::Duration => fields.push(format!("tracks.duration_seconds {direction}")),
            TrackSort::Listens => fields.push(format!("tracks.listens {direction}")),
            TrackSort::Elo => fields.push(format!("tracks.elo {direction}")),
            TrackSort::Size => fields.push(format!("tracks.size {direction}")),
            TrackSort::TrackNumber => {
                // Keep distinct albums that share a title contiguous before
                // ordering by disc and track number.
                if let Some(album_dir) = album_direction.take() {
                    fields.push(format!("tracks.album_id {album_dir}"));
                }
                fields.push(format!("tracks.disc_number {direction}"));
                fields.push(format!("tracks.track_number {direction}"));
            }
        }
    }

    if fields.is_empty() {
        fields.push("tracks.title COLLATE NOCASE ASC".to_owned());
    }
    if !sort.iter().any(|s| s.sort == TrackSort::TagOrder) {
        fields.push("tracks.id ASC".to_owned());
    }

    fields.join(", ")
}

/// The fields of the `ORDER BY` of an album listing.
fn album_order_fields(sort: &[AlbumSortOrder]) -> String {
    let mut fields = Vec::new();
    for sort in sort {
        let direction = if sort.ascending { "ASC" } else { "DESC" };
        let column = match sort.sort {
            AlbumSort::Artist => "albums.artist_sort",
            AlbumSort::ArtistName => "albums.artist COLLATE NOCASE",
            AlbumSort::Year => "albums.year",
            AlbumSort::Title => "albums.title COLLATE NOCASE",
        };
        fields.push(format!("{column} {direction}"));
    }

    if fields.is_empty() {
        fields.push("albums.artist_sort ASC".to_owned());
        fields.push("albums.year ASC".to_owned());
        fields.push("albums.artist COLLATE NOCASE ASC".to_owned());
    }
    fields.push("albums.id ASC".to_owned());

    fields.join(", ")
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
/// A track query's source and filter. When a tag is required, scan its
/// associations and look up each matching track only once.
fn tracks_from(
    filter: &TrackFilter,
    sort: &[TrackSortOrder],
    builder: &mut SqlBuilder,
) -> Result<String, CatalogError> {
    let filters = match filter {
        TrackFilter::And(filters) => filters.as_slice(),
        _ => std::slice::from_ref(filter),
    };
    let mut conditions = Vec::new();
    let tag_order = sort.iter().any(|s| s.sort == TrackSort::TagOrder);
    let mut source = if tag_order {
        tracks_with_tag_positions(filter, &mut builder.params)?.to_owned()
    } else {
        "tracks".to_owned()
    };
    let driving_tag = if source == "tracks" {
        filters.iter().enumerate().find_map(|(index, filter)| {
            tag_membership(filter, builder).map(|membership| (index, membership))
        })
    } else {
        None
    };
    if let Some((_, members)) = &driving_tag {
        source =
            format!("({members}) AS members CROSS JOIN tracks ON tracks.id = members.track_id");
    }
    for (index, filter) in filters.iter().enumerate() {
        if driving_tag.as_ref().is_some_and(|(tag, _)| *tag == index) {
            continue;
        }
        if tag_order && let TrackFilter::HasTag(tag) = filter {
            builder.params.push(Value::Text(tag.0.clone()));
            conditions.push(
                "EXISTS (SELECT 1 FROM track_tag_associations WHERE tag_id = ? AND track_id = tag_position.track_id)"
                    .to_owned(),
            );
            continue;
        }
        if let Some(sql) = builder.track_filter(filter, "tracks")? {
            conditions.push(format!("({sql})"));
        }
    }
    if !conditions.is_empty() {
        source.push_str(" WHERE ");
        source.push_str(&conditions.join(" AND "));
    }
    Ok(source)
}

fn tracks_with_tag_positions(
    filter: &TrackFilter,
    params: &mut Vec<Value>,
) -> Result<&'static str, CatalogError> {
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
    required_tags(filter, &mut tags);
    let [tag] = tags[..] else {
        return Err(CatalogError::InvalidInput(
            "TagOrder requires exactly one HasTag filter, alone or in And".into(),
        ));
    };
    params.push(Value::Text(tag.0.clone()));
    Ok("track_tag_positions tag_position \
        JOIN tracks ON tracks.id = tag_position.track_id AND tag_position.tag_id = ?")
}

#[cfg(test)]
mod tests {
    use super::*;
    use tape_core::{AlbumId, ArtistId, TrackId};

    #[test]
    fn statement_caching_is_restricted_to_bounded_fixed_shapes() {
        assert!(track_view_rows_query(TrackQuery::new()).unwrap().cacheable);
        assert!(
            track_view_rows_query(
                TrackQuery::new().filter(TrackFilter::HasTag(TagId("t1".into())))
            )
            .unwrap()
            .cacheable
        );
        assert!(
            track_view_rows_query(TrackQuery::new().filter(TrackFilter::and(vec![
                TrackFilter::HasTag(TagId("t1".into())),
                TrackFilter::Local,
            ])))
            .unwrap()
            .cacheable
        );
        assert!(
            track_view_rows_query(
                TrackQuery::new().filter(TrackFilter::Albums(vec![AlbumId("a1".into())]))
            )
            .unwrap()
            .cacheable
        );

        // Variable-length IN lists and arbitrary filter trees must bypass prepare_cached.
        assert!(
            !track_view_rows_query(TrackQuery::new().filter(TrackFilter::Ids(vec![
                TrackId("1".into()),
                TrackId("2".into()),
            ])))
            .unwrap()
            .cacheable
        );
        assert!(
            !track_view_rows_query(TrackQuery::new().filter(TrackFilter::HasAnyTag(vec![
                TagId("t1".into()),
                TagId("t2".into()),
            ])))
            .unwrap()
            .cacheable
        );
        assert!(
            !track_view_rows_query(TrackQuery::new().filter(TrackFilter::HasAllTags(vec![
                TagId("t1".into()),
                TagId("t2".into()),
            ])))
            .unwrap()
            .cacheable
        );
        assert!(
            !track_view_rows_query(TrackQuery::new().filter(TrackFilter::Albums(vec![
                AlbumId("a1".into()),
                AlbumId("a2".into()),
            ])))
            .unwrap()
            .cacheable
        );
        assert!(
            !track_view_rows_query(
                TrackQuery::new().filter(TrackFilter::Artists(vec![ArtistId("ar1".into()),]))
            )
            .unwrap()
            .cacheable
        );
    }

    #[test]
    fn rail_queries_parameterize_sampling_so_sql_shape_is_constant() {
        let s1 = crate::RailSampling {
            step: 132,
            before: 8,
            after: 64,
            tail_start: 6536,
        };
        let s2 = crate::RailSampling {
            step: 15,
            before: 8,
            after: 24,
            tail_start: 636,
        };
        let (q1, _) = album_rail_query(&TrackFilter::All, &[], s1).unwrap();
        let (q2, _) = album_rail_query(&TrackFilter::All, &[], s2).unwrap();
        assert!(q1.cacheable);
        assert!(q2.cacheable);
        assert_eq!(q1.sql, q2.sql);
        assert_ne!(q1.params, q2.params);

        let (q_var, _) =
            album_rail_query(&TrackFilter::Ids(vec![TrackId("1".into())]), &[], s1).unwrap();
        assert!(!q_var.cacheable);
    }
}
