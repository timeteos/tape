use std::collections::{BTreeSet, HashMap};
use std::ops::Range;

use tape_catalog::CatalogTrackRow;
use tape_core::{
    AlbumGroupQuery, AlbumId, AlbumQuery, AlbumSort, ArtistId, ArtistQuery, ArtistSort, BlobId,
    TrackFilter, TrackQuery, TrackSort, TrackSortOrder,
};

use crate::downloads::Failures;
use crate::managers::Library;
use crate::managers::library::LocalFiles;
use crate::modes::app::AppState;
use crate::modes::catalog_state::CatalogState;
use crate::{
    AlbumRowViewModel, AlbumSortAttribute, AlbumViewModel, AlbumsViewModel, AppError, AppResult,
    ArtistRowViewModel, ArtistViewModel, ArtistsViewModel, CatalogFilter, CatalogGroupSort,
    CatalogQuery, CatalogViewModel, FileHolder, ListingTotals, SortOrder, TrackRowViewModel,
    TrackSortAttribute, TrackSortSpec, TracksViewModel,
};

pub(super) const TRACK_ARTWORK_EDGE_PX: u32 = 64;
const ALBUM_ARTWORK_EDGE_PX: u32 = 256;

pub(crate) async fn set_query(state: &AppState, query: CatalogQuery) -> Result<(), AppError> {
    let before = state.catalog_state();
    state.update_catalog_state(|catalog| catalog.apply_query(query));
    let after = state.catalog_state();
    // Paging or sorting the same listing does not change its totals: reuse
    // them rather than reading every track again on each scroll.
    let known_totals = same_listing(&before, &after)
        .then(|| listing_totals_of(&state.current_catalog()))
        .flatten();
    let failures = crate::downloads::failures(state);
    let view = catalog_view_with(&state.library, &after, &failures, known_totals).await?;
    state.publish_catalog_for(&after, view);
    Ok(())
}

/// The same tracks, whatever their order and the loaded page.
fn same_listing(before: &CatalogState, after: &CatalogState) -> bool {
    before.scope == after.scope
        && before.selected_tags == after.selected_tags
        && before.local_only == after.local_only
        && std::mem::discriminant(&before.group_and_sort_by)
            == std::mem::discriminant(&after.group_and_sort_by)
}

fn listing_totals_of(view: &CatalogViewModel) -> Option<ListingTotals> {
    match view {
        CatalogViewModel::Tracks(data) => Some(data.totals),
        CatalogViewModel::Albums(data) => Some(data.totals),
        CatalogViewModel::Artists(data) => Some(data.totals),
        CatalogViewModel::Album(_) | CatalogViewModel::Artist(_) => None,
    }
}

/// Recompute the catalog view from the stored catalog state and publish it.
pub(crate) async fn reload(state: &AppState) -> Result<(), AppError> {
    let catalog_state = state.catalog_state();
    let failures = crate::downloads::failures(state);
    let view = catalog_view(&state.library, &catalog_state, &failures).await?;
    state.publish_catalog_for(&catalog_state, view);
    Ok(())
}

/// Reload the catalog and tags from the library database.
///
/// This used to republish every view model unchanged, which woke every
/// subscriber without new data. It now re-runs the queries so that "refresh"
/// actually picks up changes made outside the current command flow.
pub(crate) async fn refresh(state: &AppState) -> Result<(), AppError> {
    super::tags::refresh_tags_and_catalog(state).await
}

/// `failures`: the files whose download failed in this session, by blob.
pub(crate) async fn catalog_view(
    library: &Library,
    catalog_state: &CatalogState,
    failures: &Failures,
) -> AppResult<CatalogViewModel> {
    catalog_view_with(library, catalog_state, failures, None).await
}

/// `known_totals`: the listing's totals, when they are known to be current.
async fn catalog_view_with(
    library: &Library,
    catalog_state: &CatalogState,
    failures: &Failures,
    known_totals: Option<ListingTotals>,
) -> AppResult<CatalogViewModel> {
    let query = catalog_state.query();
    let local_only = catalog_state.local_only;
    eprintln!(
        "[tape-app] loading catalog view group={:?} filter={:?} local_only={} range={:?}",
        query.group_and_sort_by, query.filter, local_only, query.requested_range
    );

    let view = match &query.filter {
        CatalogFilter::Album(id) => {
            album_view(library, failures, id.clone(), query.requested_range).await?
        }
        CatalogFilter::Artist(id) => {
            artist_view(library, failures, id.clone(), query.requested_range).await?
        }
        CatalogFilter::Tags(_) => match query.group_and_sort_by {
            CatalogGroupSort::Track(sort) => {
                track_list_view(
                    library,
                    failures,
                    &query.filter,
                    local_only,
                    sort,
                    query.requested_range,
                    known_totals,
                )
                .await?
            }
            CatalogGroupSort::Album(sort) => {
                album_list_view(
                    library,
                    &query.filter,
                    local_only,
                    sort,
                    query.requested_range,
                    known_totals,
                )
                .await?
            }
            CatalogGroupSort::Artist => {
                artist_list_view(library, local_only, query.requested_range, known_totals).await?
            }
        },
    };

    eprintln!(
        "[tape-app] catalog view loaded {}",
        catalog_view_summary(&view)
    );
    Ok(view)
}

async fn track_list_view(
    library: &Library,
    failures: &Failures,
    filter: &CatalogFilter,
    local_only: bool,
    sort: TrackSortSpec,
    requested_range: Range<usize>,
    known_totals: Option<ListingTotals>,
) -> AppResult<CatalogViewModel> {
    let track_filter = track_filter(filter, local_only);
    let total_count = library
        .catalog
        .count_tracks(track_filter.clone())
        .await
        .map_err(catalog_error)?;
    let totals = match known_totals {
        Some(totals) => totals,
        None => listing_totals(library, &track_filter, TotalsOf::Tracks).await?,
    };
    let rows = library
        .catalog
        .track_view_rows(
            TrackQuery::new()
                .filter(track_filter)
                .sort_orders(track_sort_orders(sort))
                .limit(range_limit(&requested_range))
                .offset(range_offset(&requested_range)),
        )
        .await
        .map_err(catalog_error)?;
    let local = local_files(library, &rows).await?;
    let reported = reported_on(library, &rows).await;
    let rows = rows
        .into_iter()
        .map(|track| track_row_view(library, &local, failures, &reported, track))
        .collect();

    Ok(CatalogViewModel::Tracks(TracksViewModel {
        total_count,
        totals,
        sort,
        rows,
        visible_range: requested_range,
    }))
}

async fn album_list_view(
    library: &Library,
    filter: &CatalogFilter,
    local_only: bool,
    sort: [AlbumSortAttribute; 2],
    requested_range: Range<usize>,
    known_totals: Option<ListingTotals>,
) -> AppResult<CatalogViewModel> {
    let album_filter = track_filter(filter, local_only);
    let total_count = library
        .catalog
        .count_album_groups(&album_filter)
        .await
        .map_err(catalog_error)?;
    let library_is_empty = total_count == 0
        && library
            .catalog
            .count_tracks(TrackFilter::All)
            .await
            .map_err(catalog_error)?
            == 0;
    let totals = match known_totals {
        Some(totals) => totals,
        None => listing_totals(library, &album_filter, TotalsOf::AlbumTracks).await?,
    };
    let groups = library
        .catalog
        .album_groups(
            AlbumGroupQuery::new()
                .tracks_matching(album_filter)
                .sort(album_sorts(sort))
                .limit(range_limit(&requested_range))
                .offset(range_offset(&requested_range)),
        )
        .await
        .map_err(catalog_error)?;
    // The originals of the page's covers, for those without thumbnails.
    let local = library
        .local_files(groups.iter().filter_map(|album| album.cover_art.as_ref()))
        .await?;
    let ids: Vec<AlbumId> = groups.iter().filter_map(|a| a.album_id.clone()).collect();
    let files = library
        .catalog
        .album_files(&ids)
        .await
        .map_err(catalog_error)?;
    let rows: Vec<AlbumRowViewModel> = groups
        .into_iter()
        .filter_map(|album| {
            let id = album.album_id?;
            Some(AlbumRowViewModel {
                files: files.get(&id).copied().unwrap_or_default(),
                id,
                title: album.title,
                artist: album.artist_name.unwrap_or_default(),
                artwork_path: library.artwork_path_for_view(
                    album.cover_art.as_ref(),
                    local.path(album.cover_art.as_ref()),
                    ALBUM_ARTWORK_EDGE_PX,
                ),
            })
        })
        .collect();

    Ok(CatalogViewModel::Albums(AlbumsViewModel {
        total_count,
        library_is_empty,
        totals,
        sort,
        rows,
        visible_range: requested_range,
    }))
}

async fn artist_list_view(
    library: &Library,
    local_only: bool,
    requested_range: Range<usize>,
    known_totals: Option<ListingTotals>,
) -> AppResult<CatalogViewModel> {
    let total_count = library
        .catalog
        .count_artists(local_only)
        .await
        .map_err(catalog_error)?;
    // Every track has an artist: the artists listing covers every track
    // (every local track, with `local_only`).
    let totals = match known_totals {
        Some(totals) => totals,
        None => {
            let tracks = if local_only {
                TrackFilter::local()
            } else {
                TrackFilter::All
            };
            listing_totals(library, &tracks, TotalsOf::Tracks).await?
        }
    };
    let artists = library
        .catalog
        .artists(ArtistQuery {
            sort: vec![ArtistSort::Name],
            local_only,
            limit: Some(range_limit(&requested_range)),
            offset: Some(range_offset(&requested_range)),
        })
        .await
        .map_err(catalog_error)?;
    let ids: Vec<ArtistId> = artists.iter().map(|artist| artist.id.clone()).collect();
    let files = library
        .catalog
        .artist_files(&ids)
        .await
        .map_err(catalog_error)?;
    let rows: Vec<ArtistRowViewModel> = artists
        .into_iter()
        .map(|artist| ArtistRowViewModel {
            files: files.get(&artist.id).copied().unwrap_or_default(),
            id: artist.id,
            name: artist.name,
        })
        .collect();

    Ok(CatalogViewModel::Artists(ArtistsViewModel {
        total_count,
        totals,
        rows,
        visible_range: requested_range,
    }))
}

async fn album_view(
    library: &Library,
    failures: &Failures,
    album_id: AlbumId,
    requested_range: Range<usize>,
) -> AppResult<CatalogViewModel> {
    let track_rows = library
        .catalog
        .track_view_rows(
            TrackQuery::new()
                .filter(TrackFilter::album(album_id.clone()))
                .sort([TrackSort::TrackNumber, TrackSort::Title])
                .sort_ascending(true)
                .limit(range_limit(&requested_range))
                .offset(range_offset(&requested_range)),
        )
        .await
        .map_err(catalog_error)?;
    let albums = library
        .catalog
        .albums(AlbumQuery::new())
        .await
        .map_err(catalog_error)?;
    let album = albums.into_iter().find(|album| album.id == album_id);
    let name = album
        .as_ref()
        .map(|album| album.title.clone())
        .or_else(|| {
            track_rows
                .first()
                .and_then(|track| track.album_title.clone())
        })
        .unwrap_or_else(|| "Unknown album".to_owned());
    let artist_name = track_rows
        .first()
        .map(|track| track.artist_name.clone())
        .unwrap_or_default();
    let local = local_files(library, &track_rows).await?;
    let reported = reported_on(library, &track_rows).await;
    let artwork_path = track_rows.iter().find_map(|track| {
        library.artwork_path_for_view(
            track.artwork_blob_id.as_ref(),
            local.path(track.artwork_blob_id.as_ref()),
            ALBUM_ARTWORK_EDGE_PX,
        )
    });
    let tracks = track_rows
        .into_iter()
        .map(|track| track_row_view(library, &local, failures, &reported, track))
        .collect();
    let files = library
        .catalog
        .album_files(std::slice::from_ref(&album_id))
        .await
        .map_err(catalog_error)?;

    Ok(CatalogViewModel::Album(AlbumViewModel {
        files: files.get(&album_id).copied().unwrap_or_default(),
        id: album_id,
        name,
        artist_name,
        artwork_path,
        tracks,
    }))
}

async fn artist_view(
    library: &Library,
    failures: &Failures,
    artist_id: ArtistId,
    requested_range: Range<usize>,
) -> AppResult<CatalogViewModel> {
    let artists = library
        .catalog
        .artists(ArtistQuery {
            sort: vec![ArtistSort::Name],
            local_only: false,
            limit: None,
            offset: None,
        })
        .await
        .map_err(catalog_error)?;
    let name = artists
        .into_iter()
        .find(|artist| artist.id == artist_id)
        .map(|artist| artist.name)
        .unwrap_or_else(|| "Unknown artist".to_owned());
    let tracks = library
        .catalog
        .track_view_rows(
            TrackQuery::new()
                .filter(TrackFilter::artist(artist_id.clone()))
                .sort([TrackSort::Album, TrackSort::TrackNumber, TrackSort::Title])
                .sort_ascending(true)
                .limit(range_limit(&requested_range))
                .offset(range_offset(&requested_range)),
        )
        .await
        .map_err(catalog_error)?;
    let local = local_files(library, &tracks).await?;
    let reported = reported_on(library, &tracks).await;
    let album_ids: Vec<AlbumId> = tracks.iter().filter_map(|t| t.album_id.clone()).collect();
    let album_files = library
        .catalog
        .album_files(&album_ids)
        .await
        .map_err(catalog_error)?;
    let files = library
        .catalog
        .artist_files(std::slice::from_ref(&artist_id))
        .await
        .map_err(catalog_error)?;
    let mut albums = Vec::<AlbumViewModel>::new();

    for track in tracks {
        let album_id = track
            .album_id
            .clone()
            .unwrap_or_else(|| AlbumId(format!("artist:{}:unknown-album", artist_id.0)));
        let album_index = albums
            .iter()
            .position(|album| album.id == album_id)
            .unwrap_or_else(|| {
                albums.push(AlbumViewModel {
                    id: album_id.clone(),
                    name: track
                        .album_title
                        .clone()
                        .unwrap_or_else(|| "Unknown album".to_owned()),
                    artist_name: track.artist_name.clone(),
                    artwork_path: library.artwork_path_for_view(
                        track.artwork_blob_id.as_ref(),
                        local.path(track.artwork_blob_id.as_ref()),
                        ALBUM_ARTWORK_EDGE_PX,
                    ),
                    files: album_files.get(&album_id).copied().unwrap_or_default(),
                    tracks: Vec::new(),
                });
                albums.len() - 1
            });
        albums[album_index]
            .tracks
            .push(track_row_view(library, &local, failures, &reported, track));
    }

    Ok(CatalogViewModel::Artist(ArtistViewModel {
        files: files.get(&artist_id).copied().unwrap_or_default(),
        id: artist_id,
        name,
        albums,
    }))
}

/// The tracks of a library listing: the tag selection, narrowed by what is
/// on this device.
fn track_filter(filter: &CatalogFilter, local_only: bool) -> TrackFilter {
    let mut parts = vec![scope_track_filter(filter)];
    if local_only {
        parts.push(TrackFilter::local());
    }
    parts.retain(|part| *part != TrackFilter::All);
    match parts.len() {
        0 => TrackFilter::All,
        1 => parts.remove(0),
        _ => TrackFilter::and(parts),
    }
}

fn scope_track_filter(filter: &CatalogFilter) -> TrackFilter {
    match filter {
        CatalogFilter::Tags(None) => TrackFilter::All,
        CatalogFilter::Tags(Some(tags)) if tags.is_empty() => TrackFilter::has_no_tags(),
        CatalogFilter::Tags(Some(tags)) => TrackFilter::has_all_tags(
            tags.iter()
                .cloned()
                .collect::<BTreeSet<_>>()
                .into_iter()
                .collect(),
        ),
        CatalogFilter::Album(album_id) => TrackFilter::album(album_id.clone()),
        CatalogFilter::Artist(artist_id) => TrackFilter::artist(artist_id.clone()),
    }
}

fn track_sort_orders(sort: TrackSortSpec) -> Vec<TrackSortOrder> {
    sort.into_iter()
        .map(|sort| match sort {
            TrackSortAttribute::Title(order) => TrackSortOrder::new(TrackSort::Title, is_up(order)),
            TrackSortAttribute::Artist(order) => {
                TrackSortOrder::new(TrackSort::Artist, is_up(order))
            }
            TrackSortAttribute::Album(order) => TrackSortOrder::new(TrackSort::Album, is_up(order)),
            TrackSortAttribute::Year(order) => TrackSortOrder::new(TrackSort::Year, is_up(order)),
            TrackSortAttribute::TrackNumber(order) => {
                TrackSortOrder::new(TrackSort::TrackNumber, is_up(order))
            }
            TrackSortAttribute::Duration(order) => {
                TrackSortOrder::new(TrackSort::Duration, is_up(order))
            }
        })
        .collect()
}

fn is_up(order: SortOrder) -> bool {
    order == SortOrder::Up
}

fn album_sorts(sort: [AlbumSortAttribute; 2]) -> Vec<AlbumSort> {
    sort.into_iter()
        .map(|sort| match sort {
            AlbumSortAttribute::Title(_) => AlbumSort::Title,
            AlbumSortAttribute::Artist(_) => AlbumSort::Artist,
            AlbumSortAttribute::Year(_) => AlbumSort::Year,
        })
        .collect()
}

/// Which tracks a listing's totals cover.
enum TotalsOf {
    Tracks,
    /// Those in an album: the albums listing leaves the others out.
    AlbumTracks,
}

/// The length of the tracks matching `filter`, and the size of those whose
/// audio file this device reported having. From the library alone: reading
/// the device storage for every track would be too slow to do each time
/// files arrive.
async fn listing_totals(
    library: &Library,
    filter: &TrackFilter,
    of: TotalsOf,
) -> AppResult<ListingTotals> {
    let files = match of {
        TotalsOf::Tracks => library.catalog.track_files(filter).await,
        TotalsOf::AlbumTracks => library.catalog.album_track_files(filter).await,
    }
    .map_err(catalog_error)?;
    Ok(ListingTotals {
        duration_seconds: files
            .iter()
            .filter_map(|file| file.duration_seconds)
            .map(u64::from)
            .sum(),
        downloaded_bytes: files
            .iter()
            .filter(|file| file.local)
            .map(|file| file.size_bytes)
            .sum(),
    })
}

/// What this device has of the rows' audio and covers.
async fn local_files(library: &Library, rows: &[CatalogTrackRow]) -> AppResult<LocalFiles> {
    library
        .local_files(
            rows.iter()
                .flat_map(|row| [row.blob_id.as_ref(), row.artwork_blob_id.as_ref()])
                .flatten(),
        )
        .await
}

/// For each audio file of `rows`, the other members that reported having
/// it, read once per page. A failure is logged and shows none: the view
/// does not depend on it.
async fn reported_on(
    library: &Library,
    rows: &[CatalogTrackRow],
) -> HashMap<BlobId, Vec<FileHolder>> {
    let blobs: Vec<BlobId> = rows.iter().filter_map(|row| row.blob_id.clone()).collect();
    let holders = match library.catalog.file_holders_among(&blobs).await {
        Ok(holders) => holders,
        Err(error) => {
            eprintln!("[tape-app] could not read who reported the files: {error}");
            return HashMap::new();
        }
    };
    let this_device = library.device_id();
    holders
        .into_iter()
        .map(|(blob, devices)| {
            let members = devices
                .into_iter()
                .filter(|device| device.id != this_device)
                .map(|device| FileHolder {
                    device_id: crate::tape::device_text(device.id),
                    name: device.name,
                })
                .collect();
            (blob, members)
        })
        .collect()
}

fn track_row_view(
    library: &Library,
    local: &LocalFiles,
    failures: &Failures,
    reported: &HashMap<BlobId, Vec<FileHolder>>,
    track: CatalogTrackRow,
) -> TrackRowViewModel {
    let reported_on = track
        .blob_id
        .as_ref()
        .and_then(|blob| reported.get(blob))
        .cloned()
        .unwrap_or_default();
    let file = local.file_status(track.blob_id.as_ref(), failures);
    let artwork_path = library.artwork_path_for_view(
        track.artwork_blob_id.as_ref(),
        local.path(track.artwork_blob_id.as_ref()),
        TRACK_ARTWORK_EDGE_PX,
    );
    TrackRowViewModel {
        id: track.track_id,
        title: track.title,
        artist: track.artist_name,
        album: track.album_title,
        artwork_path,
        duration_ms: track
            .duration_seconds
            .map(u64::from)
            .map(|seconds| seconds * 1_000),
        blob: track.blob_id,
        file,
        reported_on,
    }
}

fn range_limit(range: &Range<usize>) -> u32 {
    u32::try_from(range.end.saturating_sub(range.start)).unwrap_or(u32::MAX)
}

fn range_offset(range: &Range<usize>) -> u32 {
    u32::try_from(range.start).unwrap_or(u32::MAX)
}

fn catalog_error(error: tape_catalog::CatalogError) -> AppError {
    AppError::new(format!("catalog error: {error}"))
}

fn catalog_view_summary(view: &CatalogViewModel) -> String {
    match view {
        CatalogViewModel::Tracks(view) => format!("tracks rows={}", view.rows.len()),
        CatalogViewModel::Albums(view) => format!("albums rows={}", view.rows.len()),
        CatalogViewModel::Album(view) => format!("album tracks={}", view.tracks.len()),
        CatalogViewModel::Artists(view) => format!("artists rows={}", view.rows.len()),
        CatalogViewModel::Artist(view) => {
            let tracks: usize = view.albums.iter().map(|album| album.tracks.len()).sum();
            format!("artist albums={} tracks={}", view.albums.len(), tracks)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tape_core::TagId;

    #[test]
    fn local_only_combines_with_tags() {
        assert_eq!(
            track_filter(&CatalogFilter::Tags(None), false),
            TrackFilter::All
        );
        assert_eq!(
            track_filter(&CatalogFilter::Tags(None), true),
            TrackFilter::local()
        );
        let tags = CatalogFilter::Tags(Some([TagId::from("tag:jazz")].into()));
        assert_eq!(
            track_filter(&tags, true),
            TrackFilter::and(vec![
                TrackFilter::has_all_tags(vec![TagId::from("tag:jazz")]),
                TrackFilter::local(),
            ])
        );
    }
}
