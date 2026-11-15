pub(crate) mod search;
pub(crate) mod tags;

use std::collections::HashMap;
use std::ops::Range;

use tape_catalog::CatalogTrackRow;
use tape_core::{
    AlbumGroupQuery, AlbumId, AlbumSort, ArtistId, ArtistQuery, ArtistSort, BlobId, TagId,
    TrackFilter, TrackQuery, TrackSort, TrackSortOrder,
};

use crate::CatalogCommand;
use crate::files::downloads::Failures;
use crate::state::app::AppState;
use crate::state::catalog_state::{CatalogState, Listing, Page, Shown, selection_key};
use crate::store::Library;
use crate::store::config_store::{ListingView, ListingViewColumn as Column};
use crate::store::library::LocalFiles;
use crate::{
    AlbumRowViewModel, AlbumSortAttribute, AlbumSortSpec, AlbumViewModel, AlbumsViewModel,
    AppResult, ArtistRowViewModel, ArtistViewModel, ArtistsViewModel, CatalogViewModel,
    DEFAULT_ALBUM_SORT, DEFAULT_TRACK_SORT, FileHolder, ListingTotals, MAX_TRACK_ROWS, SortOrder,
    TAG_TRACK_SORT, TrackRowViewModel, TrackSortAttribute, TrackSortSpec, TracksViewModel,
    decode_album_sort, decode_track_sort, duration_ms, encode_album_sort, encode_track_sort,
    prepend_track_sort,
};

/// These only say what to show: the views follow, computed by the session's
/// projections, and the next command does not wait.
pub(crate) async fn handle(state: &AppState, command: CatalogCommand) -> AppResult<()> {
    match command {
        CatalogCommand::SearchPalette(text) => state.projections().search(text),
        CatalogCommand::ShowTracks { range } => {
            show(state, "tracks", range).await?;
        }
        CatalogCommand::ShowAlbums => show(state, "albums", FIRST_TRACK_ROWS).await?,
        CatalogCommand::ShowArtists => show(state, "artists", FIRST_TRACK_ROWS).await?,
        CatalogCommand::SetTrackSort(attribute) => {
            let shown = state
                .catalog_state
                .read(|catalog| match &catalog.library.shown {
                    Shown::Tracks { sort, .. }
                        if catalog.page.is_none()
                            && (attribute != TrackSortAttribute::TagOrder
                                || is_one_tag(&catalog.library.selected_tags)) =>
                    {
                        Some((
                            selection_key(&catalog.library.selected_tags),
                            prepend_track_sort(attribute, *sort),
                        ))
                    }
                    _ => None,
                });
            if let Some((key, sort)) = shown {
                let sort_text = encode_track_sort(&sort);
                state
                    .device
                    .store
                    .set_listing_view(&key, Column::TrackSort, &sort_text)
                    .await?;
                state.update_catalog_state(|catalog| catalog.set_track_sort(sort));
            }
        }
        CatalogCommand::SetAlbumSort(attribute) => {
            let shown = state
                .catalog_state
                .read(|catalog| match &catalog.library.shown {
                    Shown::Albums { sort } if catalog.page.is_none() => Some((
                        selection_key(&catalog.library.selected_tags),
                        [attribute, sort[0]],
                    )),
                    _ => None,
                });
            if let Some((key, sort)) = shown {
                let sort_text = encode_album_sort(&sort);
                state
                    .device
                    .store
                    .set_listing_view(&key, Column::AlbumSort, &sort_text)
                    .await?;
                state.update_catalog_state(|catalog| catalog.set_album_sort(sort));
            }
        }
        CatalogCommand::OpenAlbum(id) => {
            state.update_catalog_state(|catalog| catalog.open(Page::Album(id)));
        }
        CatalogCommand::OpenArtist(id) => {
            state.update_catalog_state(|catalog| catalog.open(Page::Artist(id)));
        }
        CatalogCommand::ClosePage => state.update_catalog_state(CatalogState::close_page),
        CatalogCommand::SetTrackRange(range) => {
            state.update_catalog_state(|catalog| catalog.set_track_range(range));
        }
        CatalogCommand::SetLocalOnly(local_only) => {
            state.update_catalog_state(|catalog| catalog.set_local_only(local_only));
        }
        CatalogCommand::SetTagFilter { tag_ids } => return tags::set_filter(state, tag_ids).await,
        CatalogCommand::RefreshLibrary => state.data_changed(),
    }
    Ok(())
}

/// The rows of the tracks the core asks for when the UI did not say.
pub(crate) const FIRST_TRACK_ROWS: Range<usize> = 0..MAX_TRACK_ROWS;

/// Whether the selection is exactly one tag: the only one a tag's order applies to.
fn is_one_tag(selected_tags: &Option<Vec<TagId>>) -> bool {
    matches!(selected_tags, Some(tags) if tags.len() == 1)
}

/// Show `kind` (`tracks`, `albums`, `artists`) for the tag selection, in the
/// sort this device remembers for it, and remember it as the selection's
/// listing.
async fn show(state: &AppState, kind: &str, range: Range<usize>) -> AppResult<()> {
    let selection = state
        .catalog_state
        .read(|catalog| catalog.library.selected_tags.clone());
    let key = selection_key(&selection);
    let store = &state.device.store;
    let shown = shown(&store.listing_view(&key).await?, &selection, kind, range);
    store.set_listing_view(&key, Column::Shown, kind).await?;
    state.update_catalog_state(|catalog| catalog.show(shown));
    Ok(())
}

/// What a library opens on: the listing all the music last showed on this
/// device, albums the first time, which is then remembered. The default when
/// the device database cannot say: opening never depends on it.
pub(crate) async fn first_listing(state: &AppState) -> Shown {
    let store = &state.device.store;
    let remembered = async {
        let key = selection_key(&None);
        let row = store.listing_view(&key).await?;
        let shown = shown(
            &row,
            &None,
            remembered_kind(&row, "albums"),
            FIRST_TRACK_ROWS,
        );
        store
            .set_listing_view(&key, Column::Shown, shown.kind())
            .await?;
        AppResult::Ok(shown)
    };
    remembered.await.unwrap_or_else(|error| {
        log::warn!("cannot read the listing last shown: {error}");
        shown(&ListingView::default(), &None, "albums", FIRST_TRACK_ROWS)
    })
}

/// The listing a view last showed, `default` if it never showed one (or the
/// text is not a listing).
pub(crate) fn remembered_kind<'a>(row: &'a ListingView, default: &'a str) -> &'a str {
    match row.shown.as_deref() {
        Some(kind @ ("tracks" | "albums" | "artists")) => kind,
        _ => default,
    }
}

/// The listing `kind` (as [`remembered_kind`] gives it) with the sort the
/// view remembers for it, the default otherwise (the tag's order for one tag).
/// `range` is the tracks' rows.
pub(crate) fn shown(
    row: &ListingView,
    selected_tags: &Option<Vec<TagId>>,
    kind: &str,
    range: Range<usize>,
) -> Shown {
    match kind {
        "tracks" => Shown::Tracks {
            sort: row
                .track_sort
                .as_deref()
                .and_then(decode_track_sort)
                .unwrap_or(if is_one_tag(selected_tags) {
                    TAG_TRACK_SORT
                } else {
                    DEFAULT_TRACK_SORT
                }),
            range,
        },
        "albums" => Shown::Albums {
            sort: row
                .album_sort
                .as_deref()
                .and_then(decode_album_sort)
                .unwrap_or(DEFAULT_ALBUM_SORT),
        },
        _ => Shown::Artists,
    }
}

pub(crate) const TRACK_ARTWORK_EDGE_PX: u32 = 64;
const ALBUM_ARTWORK_EDGE_PX: u32 = 256;

/// The same tracks, whatever their order and the loaded page.
pub(crate) fn same_listing(before: &CatalogState, after: &CatalogState) -> bool {
    let (left, right) = (&before.library, &after.library);
    before.page == after.page
        && left.selected_tags == right.selected_tags
        && left.local_only == right.local_only
        && std::mem::discriminant(&left.shown) == std::mem::discriminant(&right.shown)
}

pub(crate) fn listing_totals_of(view: &CatalogViewModel) -> Option<ListingTotals> {
    match view {
        CatalogViewModel::Tracks(data) => Some(data.totals),
        CatalogViewModel::Albums(data) => Some(data.totals),
        CatalogViewModel::Artists(data) => Some(data.totals),
        CatalogViewModel::Album(_) | CatalogViewModel::Artist(_) => None,
    }
}

/// The tracks the catalog shows for `state`, all of them, in their order.
/// The albums and artists listings list their tracks in one fixed order.
/// The track listing takes the rows asked for; playback adds `local()`.
pub(crate) fn listing_tracks_query(state: &CatalogState) -> TrackQuery {
    match (&state.page, &state.library.shown) {
        (Some(Page::Album(id)), _) => album_tracks(id),
        (Some(Page::Artist(id)), _) => artist_tracks(id),
        (None, Shown::Tracks { sort, .. }) => library_tracks(&state.library, *sort),
        (None, Shown::Albums { .. } | Shown::Artists) => TrackQuery::new()
            .filter(track_filter(
                &state.library.selected_tags,
                state.library.local_only,
            ))
            .sort([
                TrackSort::Artist,
                TrackSort::Album,
                TrackSort::TrackNumber,
                TrackSort::Title,
            ]),
    }
}

fn album_tracks(id: &AlbumId) -> TrackQuery {
    TrackQuery::new()
        .filter(TrackFilter::album(id.clone()))
        .sort([TrackSort::TrackNumber, TrackSort::Title])
}

fn artist_tracks(id: &ArtistId) -> TrackQuery {
    TrackQuery::new()
        .filter(TrackFilter::artist(id.clone()))
        .sort([TrackSort::Album, TrackSort::TrackNumber, TrackSort::Title])
}

fn library_tracks(listing: &Listing, sort: TrackSortSpec) -> TrackQuery {
    // A remembered sort can outlive its tag, and the catalog refuses a
    // tag's order without exactly one tag.
    let one_tag = is_one_tag(&listing.selected_tags);
    let mut orders = track_sort_orders(sort);
    orders.retain(|order| one_tag || order.sort != TrackSort::TagOrder);
    TrackQuery::new()
        .filter(track_filter(&listing.selected_tags, listing.local_only))
        .sort_orders(orders)
}

/// `filter`, narrowed to what is on this device.
pub(crate) fn with_local(filter: TrackFilter) -> TrackFilter {
    if filter == TrackFilter::All {
        TrackFilter::local()
    } else {
        TrackFilter::and(vec![filter, TrackFilter::local()])
    }
}

/// The catalog view for `state`, as the library is now.
/// `failures`: the files whose download failed in this session, by blob.
/// `known_totals`: the listing's totals, when they are known to be current.
pub(crate) async fn catalog_view(
    library: &Library,
    state: &CatalogState,
    failures: &Failures,
    known_totals: Option<ListingTotals>,
) -> AppResult<CatalogViewModel> {
    log::debug!("loading catalog view {state:?}");
    let listing = &state.library;
    let view = match (&state.page, &listing.shown) {
        (Some(Page::Album(id)), _) => album_view(library, failures, id).await?,
        (Some(Page::Artist(id)), _) => artist_view(library, failures, id).await?,
        (None, Shown::Tracks { sort, range }) => {
            track_list_view(library, failures, listing, *sort, range, known_totals).await?
        }
        (None, Shown::Albums { sort }) => {
            album_list_view(library, listing, *sort, known_totals).await?
        }
        (None, Shown::Artists) => artist_list_view(library, listing, known_totals).await?,
    };
    log::debug!("catalog view loaded {}", catalog_view_summary(&view));
    Ok(view)
}

async fn track_list_view(
    library: &Library,
    failures: &Failures,
    listing: &Listing,
    sort: TrackSortSpec,
    range: &Range<usize>,
    known_totals: Option<ListingTotals>,
) -> AppResult<CatalogViewModel> {
    let query = library_tracks(listing, sort);
    let total_count = library.catalog.count_tracks(query.filter.clone()).await?;
    let totals = match known_totals {
        Some(totals) => totals,
        None => listing_totals(library, &query.filter, TotalsOf::Tracks).await?,
    };
    let rows = library
        .catalog
        .track_view_rows(query.limit(range_limit(range)).offset(range_offset(range)))
        .await?;
    let local = local_files(library, &rows).await?;
    let reported = reported_on(library, &rows).await;
    let rows = rows
        .into_iter()
        .map(|track| track_row_view(library, &local, failures, &reported, track))
        .collect::<Vec<_>>();
    let visible_range = range.start..range.start + rows.len();
    log::info!("track rows {visible_range:?} of {total_count} loaded");

    Ok(CatalogViewModel::Tracks(TracksViewModel {
        total_count,
        totals,
        sort,
        visible_range,
        rows,
    }))
}

async fn album_list_view(
    library: &Library,
    listing: &Listing,
    sort: AlbumSortSpec,
    known_totals: Option<ListingTotals>,
) -> AppResult<CatalogViewModel> {
    let album_filter = track_filter(&listing.selected_tags, listing.local_only);
    let total_count = library.catalog.count_album_groups(&album_filter).await?;
    let library_is_empty =
        total_count == 0 && library.catalog.count_tracks(TrackFilter::All).await? == 0;
    let totals = match known_totals {
        Some(totals) => totals,
        None => listing_totals(library, &album_filter, TotalsOf::AlbumTracks).await?,
    };
    let groups = library
        .catalog
        .album_groups(
            AlbumGroupQuery::new()
                .tracks_matching(album_filter)
                .sort(album_sorts(sort)),
        )
        .await?;
    // The originals of the page's covers, for those without thumbnails.
    let local = library
        .local_files(groups.iter().filter_map(|album| album.cover_art.as_ref()))
        .await?;
    let ids: Vec<AlbumId> = groups.iter().filter_map(|a| a.album_id.clone()).collect();
    let files = library.catalog.album_files(&ids).await?;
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
        visible_range: 0..rows.len(),
        rows,
    }))
}

async fn artist_list_view(
    library: &Library,
    listing: &Listing,
    known_totals: Option<ListingTotals>,
) -> AppResult<CatalogViewModel> {
    let filter = track_filter(&listing.selected_tags, listing.local_only);
    let totals = match known_totals {
        Some(totals) => totals,
        None => listing_totals(library, &filter, TotalsOf::Tracks).await?,
    };
    let artists = library
        .catalog
        .artists(ArtistQuery {
            sort: vec![ArtistSort::Name],
            filter,
            limit: None,
            offset: None,
        })
        .await?;
    let total_count = artists.len();
    let ids: Vec<ArtistId> = artists.iter().map(|artist| artist.id.clone()).collect();
    let files = library.catalog.artist_files(&ids).await?;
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
        visible_range: 0..rows.len(),
        rows,
    }))
}

async fn album_view(
    library: &Library,
    failures: &Failures,
    album_id: &AlbumId,
) -> AppResult<CatalogViewModel> {
    let track_rows = library
        .catalog
        .track_view_rows(album_tracks(album_id))
        .await?;
    let album = library.catalog.album(album_id).await?;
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
        .album_files(std::slice::from_ref(album_id))
        .await?;

    Ok(CatalogViewModel::Album(AlbumViewModel {
        files: files.get(album_id).copied().unwrap_or_default(),
        id: album_id.clone(),
        name,
        artist_name,
        artwork_path,
        tracks,
    }))
}

async fn artist_view(
    library: &Library,
    failures: &Failures,
    artist_id: &ArtistId,
) -> AppResult<CatalogViewModel> {
    let name = library
        .catalog
        .artist(artist_id)
        .await?
        .map(|artist| artist.name)
        .unwrap_or_else(|| "Unknown artist".to_owned());
    let tracks = library
        .catalog
        .track_view_rows(artist_tracks(artist_id))
        .await?;
    let local = local_files(library, &tracks).await?;
    let reported = reported_on(library, &tracks).await;
    let album_ids: Vec<AlbumId> = tracks.iter().filter_map(|t| t.album_id.clone()).collect();
    let album_files = library.catalog.album_files(&album_ids).await?;
    let files = library
        .catalog
        .artist_files(std::slice::from_ref(artist_id))
        .await?;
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
        files: files.get(artist_id).copied().unwrap_or_default(),
        id: artist_id.clone(),
        name,
        albums,
    }))
}

/// The tracks of a library listing: the tag selection, narrowed by what is
/// on this device.
fn track_filter(selected_tags: &Option<Vec<TagId>>, local_only: bool) -> TrackFilter {
    // The selection is kept sorted and de-duplicated.
    let mut parts = vec![match selected_tags {
        None => TrackFilter::All,
        Some(tags) if tags.is_empty() => TrackFilter::has_no_tags(),
        // Alone, it is what a tag's order sorts on.
        Some(tags) if tags.len() == 1 => TrackFilter::has_tag(tags[0].clone()),
        Some(tags) => TrackFilter::has_all_tags(tags.clone()),
    }];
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

fn track_sort_orders(sort: TrackSortSpec) -> Vec<TrackSortOrder> {
    sort.into_iter()
        .map(|sort| match sort {
            TrackSortAttribute::TagOrder => TrackSortOrder::new(TrackSort::TagOrder, true),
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

fn album_sorts(sort: AlbumSortSpec) -> Vec<AlbumSort> {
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
    }?;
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
    let blobs: Vec<BlobId> = rows.iter().filter_map(|row| row.blob_id).collect();
    let holders = match library.catalog.file_holders_among(&blobs).await {
        Ok(holders) => holders,
        Err(error) => {
            log::warn!("could not read who reported the files: {error}");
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
        duration_ms: duration_ms(track.duration_seconds),
        blob: track.blob_id,
        file,
        reported_on,
    }
}

/// The rows read for `range`: at most `MAX_TRACK_ROWS`, whatever is asked.
fn range_limit(range: &Range<usize>) -> u32 {
    let rows = range.end.saturating_sub(range.start).min(MAX_TRACK_ROWS);
    u32::try_from(rows).unwrap_or(u32::MAX)
}

fn range_offset(range: &Range<usize>) -> u32 {
    u32::try_from(range.start).unwrap_or(u32::MAX)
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

    #[test]
    fn a_view_reads_at_most_max_track_rows() {
        assert_eq!(range_limit(&(10..20)), 10);
        assert_eq!(range_limit(&(0..MAX_TRACK_ROWS)), MAX_TRACK_ROWS as u32);
        assert_eq!(range_limit(&(500..usize::MAX)), MAX_TRACK_ROWS as u32);
        assert_eq!(range_limit(&Range { start: 20, end: 10 }), 0);
    }

    #[test]
    fn local_only_combines_with_tags() {
        assert_eq!(track_filter(&None, false), TrackFilter::All);
        assert_eq!(track_filter(&None, true), TrackFilter::local());
        let tags = Some(vec![TagId::from("tag:jazz")]);
        assert_eq!(
            track_filter(&tags, true),
            TrackFilter::and(vec![
                TrackFilter::has_tag(TagId::from("tag:jazz")),
                TrackFilter::local(),
            ])
        );
        let tags = Some(vec![TagId::from("tag:jazz"), TagId::from("tag:rock")]);
        assert_eq!(
            track_filter(&tags, false),
            TrackFilter::has_all_tags(vec![TagId::from("tag:jazz"), TagId::from("tag:rock")])
        );
    }
}
