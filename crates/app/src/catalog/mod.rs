pub(crate) mod search;
pub(crate) mod tags;

use std::collections::HashMap;
use std::ops::Range;

use tape_catalog::CatalogTrackRow;
use tape_core::{
    AlbumGroupQuery, AlbumId, AlbumSort, AlbumSortOrder, ArtistId, ArtistQuery, ArtistSort, BlobId,
    TagId, TrackFilter, TrackQuery, TrackSort, TrackSortOrder,
};

use crate::CatalogCommand;
use crate::files::downloads::Failures;
use crate::state::app::AppState;
use crate::state::catalog_state::{CatalogState, Listing, ListingKind, Page, Shown, selection_key};
use crate::store::Library;
use crate::store::config_store::ListingView;
use crate::store::library::LocalFiles;
use crate::view_models::sort_first;
use crate::{
    AlbumDiscViewModel, AlbumRowViewModel, AlbumSortKey, AlbumViewModel, AlbumsViewModel,
    AppResult, ArtistRowViewModel, ArtistViewModel, ArtistsViewModel, CatalogViewModel, FileHolder,
    ListingFilter, ListingRail, ListingTotals, MAX_ROWS, RAIL_TICKS, SortBy, SortOrder,
    TrackRowViewModel, TrackSortKey, TracksViewModel, default_album_sort, default_track_sort,
    duration_ms, tag_track_sort,
};

/// Listing/search commands say what to show; session projections compute them.
/// Listening statistics are read once on request and published directly.
pub(crate) async fn handle(state: &AppState, command: CatalogCommand) -> AppResult<()> {
    match command {
        CatalogCommand::ShowListeningStats { period, back } => {
            crate::listening_stats::show(state, period, back).await?
        }
        CatalogCommand::SearchPalette(text) => state.projections().search(text),
        CatalogCommand::ShowTracks => show(state, ListingKind::Tracks).await?,
        CatalogCommand::ShowAlbums => show(state, ListingKind::Albums).await?,
        CatalogCommand::ShowArtists => show(state, ListingKind::Artists).await?,
        CatalogCommand::SetTrackSort(first) => {
            let first = SortBy {
                // The tag's order is never reversed.
                order: if first.key == TrackSortKey::TagOrder {
                    SortOrder::Up
                } else {
                    first.order
                },
                ..first
            };
            let shown = state
                .catalog_state
                .read(|catalog| match &catalog.library.shown {
                    Shown::Tracks { sort }
                        if catalog.page.is_none()
                            && (first.key != TrackSortKey::TagOrder
                                || is_one_tag(&catalog.library.selected_tags)) =>
                    {
                        Some((
                            selection_key(&catalog.library.selected_tags),
                            sort_first(first, sort),
                        ))
                    }
                    _ => None,
                });
            if let Some((key, sort)) = shown {
                state.device.store.set_track_sort(&key, &sort).await?;
                state.update_catalog_state(|catalog| catalog.set_track_sort(sort));
            }
        }
        CatalogCommand::DeleteTracks(scope) => {
            crate::files::cleanup::delete_tracks(state, scope).await?
        }
        CatalogCommand::SetAlbumSort(first) => {
            let shown = state
                .catalog_state
                .read(|catalog| match &catalog.library.shown {
                    Shown::Albums { sort } if catalog.page.is_none() => Some((
                        selection_key(&catalog.library.selected_tags),
                        sort_first(first, sort),
                    )),
                    _ => None,
                });
            if let Some((key, sort)) = shown {
                state.device.store.set_album_sort(&key, &sort).await?;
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
        CatalogCommand::SetRange(range) => {
            state.update_catalog_state(|catalog| catalog.set_range(range));
        }
        CatalogCommand::SetLocalOnly(local_only) => {
            state.update_catalog_state(|catalog| catalog.set_local_only(local_only));
        }
        CatalogCommand::SetTagFilter { tag_ids } => return tags::set_filter(state, tag_ids).await,
        CatalogCommand::RefreshLibrary => state.data_changed(),
    }
    Ok(())
}

/// The rows the core asks for when the UI did not say.
pub(crate) const FIRST_ROWS: Range<usize> = 0..MAX_ROWS;

/// Whether the selection is exactly one tag: the only one a tag's order applies to.
fn is_one_tag(selected_tags: &Option<Vec<TagId>>) -> bool {
    matches!(selected_tags, Some(tags) if tags.len() == 1)
}

/// Show `kind` for the tag selection, in the sort this device remembers for
/// it, and remember it as the selection's listing.
async fn show(state: &AppState, kind: ListingKind) -> AppResult<()> {
    let selection = state
        .catalog_state
        .read(|catalog| catalog.library.selected_tags.clone());
    let key = selection_key(&selection);
    let store = &state.device.store;
    let shown = shown(&store.listing_view(&key).await?, &selection, kind);
    store.set_listing_kind(&key, kind).await?;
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
        let kind = row.kind.unwrap_or(ListingKind::Albums);
        let shown = shown(&row, &None, kind);
        store.set_listing_kind(&key, kind).await?;
        AppResult::Ok(shown)
    };
    remembered.await.unwrap_or_else(|error| {
        log::warn!("cannot read the listing last shown: {error}");
        shown(&ListingView::default(), &None, ListingKind::Albums)
    })
}

/// The listing `kind` with the sort the view remembers for it, the default
/// otherwise (the tag's order for one tag).
pub(crate) fn shown(
    row: &ListingView,
    selected_tags: &Option<Vec<TagId>>,
    kind: ListingKind,
) -> Shown {
    match kind {
        ListingKind::Tracks => Shown::Tracks {
            sort: row.track_sort.unwrap_or_else(|| {
                if is_one_tag(selected_tags) {
                    tag_track_sort()
                } else {
                    default_track_sort()
                }
            }),
        },
        ListingKind::Albums => Shown::Albums {
            sort: row.album_sort.unwrap_or_else(default_album_sort),
        },
        ListingKind::Artists => Shown::Artists,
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

/// What a listing's view has that its other views of the same tracks reuse.
#[derive(Debug, Clone)]
pub(crate) struct Known {
    pub totals: ListingTotals,
    /// The listing's rows: the same in any order.
    pub total_count: usize,
    /// The order the rail is for: any key of the sort changes it.
    pub shown: Shown,
    pub rail: ListingRail,
}

pub(crate) fn known_of(view: &CatalogViewModel) -> Option<Known> {
    let (totals, total_count, shown, rail) = match view {
        CatalogViewModel::Tracks(data) => (
            data.totals,
            data.total_count,
            Shown::Tracks { sort: data.sort },
            &data.rail,
        ),
        CatalogViewModel::Albums(data) => (
            data.totals,
            data.total_count,
            Shown::Albums { sort: data.sort },
            &data.rail,
        ),
        CatalogViewModel::Artists(data) => {
            (data.totals, data.total_count, Shown::Artists, &data.rail)
        }
        CatalogViewModel::Album(_) | CatalogViewModel::Artist(_) => return None,
    };
    Some(Known {
        totals,
        total_count,
        shown,
        rail: rail.clone(),
    })
}

/// The tracks the catalog shows for `state`, all of them, in their order.
/// The albums and artists listings list their tracks in one fixed order.
/// The track listing takes the rows asked for; playback adds `local()`.
pub(crate) fn listing_tracks_query(state: &CatalogState) -> TrackQuery {
    match (&state.page, &state.library.shown) {
        (Some(Page::Album(id)), _) => album_tracks(id),
        (Some(Page::Artist(id)), _) => artist_tracks(id),
        (None, Shown::Tracks { sort }) => library_tracks(&state.library, sort),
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

/// The album or artist page open, if it has no track left (deleted here or
/// on another device): it is closed, back to the listing under it.
pub(crate) async fn close_gone_page(state: &AppState) -> AppResult<()> {
    let Some(page) = state.catalog_state.read(|catalog| catalog.page.clone()) else {
        return Ok(());
    };
    let filter = match &page {
        Page::Album(id) => TrackFilter::album(id.clone()),
        Page::Artist(id) => TrackFilter::artist(id.clone()),
    };
    if state.library.catalog.count_tracks(filter).await? == 0 {
        // Unless another page was opened meanwhile.
        state.update_catalog_state(|catalog| {
            if catalog.page.as_ref() == Some(&page) {
                catalog.close_page();
            }
        });
    }
    Ok(())
}

pub(crate) fn album_tracks(id: &AlbumId) -> TrackQuery {
    TrackQuery::new()
        .filter(TrackFilter::album(id.clone()))
        .sort([TrackSort::TrackNumber, TrackSort::Title])
}

fn artist_tracks(id: &ArtistId) -> TrackQuery {
    TrackQuery::new()
        .filter(TrackFilter::artist(id.clone()))
        .sort([TrackSort::Album, TrackSort::TrackNumber, TrackSort::Title])
}

fn library_tracks(listing: &Listing, sort: &[SortBy<TrackSortKey>]) -> TrackQuery {
    // A remembered sort can outlive its tag, and the catalog refuses a
    // tag's order without exactly one tag.
    let one_tag = is_one_tag(&listing.selected_tags);
    let mut orders = track_sort_orders(sort);
    orders.retain(|order| one_tag || order.sort != TrackSort::TagOrder);
    // After the sort's three keys, an album's tracks come in their order.
    if !orders
        .iter()
        .any(|order| order.sort == TrackSort::TrackNumber)
    {
        orders.push(TrackSortOrder::new(TrackSort::TrackNumber, true));
    }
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
/// `known`: what the listing's view has that is known to be current.
pub(crate) async fn catalog_view(
    library: &Library,
    state: &CatalogState,
    failures: &Failures,
    known: Option<Known>,
) -> AppResult<CatalogViewModel> {
    log::debug!("loading catalog view {state:?}");
    let listing = &state.library;
    let view = match (&state.page, &listing.shown) {
        (Some(Page::Album(id)), _) => album_view(library, failures, id).await?,
        (Some(Page::Artist(id)), _) => artist_view(library, failures, id).await?,
        (None, Shown::Tracks { sort }) => {
            track_list_view(library, failures, listing, sort, known).await?
        }
        (None, Shown::Albums { sort }) => album_list_view(library, listing, sort, known).await?,
        (None, Shown::Artists) => artist_list_view(library, listing, known).await?,
    };
    log::debug!("catalog view loaded {}", catalog_view_summary(&view));
    Ok(view)
}

fn listing_filter(listing: &Listing) -> ListingFilter {
    ListingFilter {
        tags: listing.selected_tags.clone(),
        local_only: listing.local_only,
    }
}

/// The totals and row count, and the rail, of a listing shown in order
/// `shown`: those `known` has (the rail only for the same order), else `None`.
fn reuse(
    known: Option<Known>,
    shown: &Shown,
) -> (Option<(ListingTotals, usize)>, Option<ListingRail>) {
    match known {
        Some(known) if known.shown == *shown => {
            (Some((known.totals, known.total_count)), Some(known.rail))
        }
        Some(known) => (Some((known.totals, known.total_count)), None),
        None => (None, None),
    }
}

/// The rows between two ticks of a listing of `total_count` rows.
fn rail_step(total_count: usize) -> usize {
    total_count.div_ceil(RAIL_TICKS).max(1)
}

async fn track_list_view(
    library: &Library,
    failures: &Failures,
    listing: &Listing,
    sort: &crate::TrackSortSpec,
    known: Option<Known>,
) -> AppResult<CatalogViewModel> {
    let query = library_tracks(listing, sort);
    let range = &listing.range;
    let (totals, rail) = reuse(known, &Shown::Tracks { sort: *sort });
    let (totals, total_count) = match totals {
        Some(totals) => totals,
        None => (
            listing_totals(library, &query.filter).await?,
            library.catalog.count_tracks(query.filter.clone()).await?,
        ),
    };
    let rail = match rail {
        Some(rail) => rail,
        None => {
            let step = rail_step(total_count);
            let ticks = library
                .catalog
                .track_rail(&query.filter, &query.sort, step)
                .await?;
            ListingRail { step, ticks }
        }
    };
    let rows = library
        .catalog
        .track_view_rows(query.limit(range_limit(range)).offset(range_offset(range)))
        .await?;
    let local = local_files(library, &rows).await?;
    let reported = reported_on(library, &rows, &local).await;
    let rows = rows
        .into_iter()
        .map(|track| track_row_view(library, &local, failures, &reported, track))
        .collect::<Vec<_>>();
    let visible_range = range.start..range.start + rows.len();
    log::info!("track rows {visible_range:?} of {total_count} loaded");

    Ok(CatalogViewModel::Tracks(TracksViewModel {
        filter: listing_filter(listing),
        total_count,
        totals,
        sort: *sort,
        rail,
        visible_range,
        rows: rows.into(),
    }))
}

async fn album_list_view(
    library: &Library,
    listing: &Listing,
    sort: &crate::AlbumSortSpec,
    known: Option<Known>,
) -> AppResult<CatalogViewModel> {
    let album_filter = track_filter(&listing.selected_tags, listing.local_only);
    let range = &listing.range;
    let (totals, rail) = reuse(known, &Shown::Albums { sort: *sort });
    let (totals, total_count) = match totals {
        Some(totals) => totals,
        None => (
            listing_totals(library, &album_filter).await?,
            library.catalog.count_album_groups(&album_filter).await?,
        ),
    };
    let library_is_empty =
        total_count == 0 && library.catalog.count_tracks(TrackFilter::All).await? == 0;
    let rail = match rail {
        Some(rail) => rail,
        None => {
            let step = rail_step(total_count);
            let ticks = library
                .catalog
                .album_rail(&album_filter, &album_sorts(sort), step)
                .await?;
            ListingRail { step, ticks }
        }
    };
    let groups = library
        .catalog
        .album_groups(
            AlbumGroupQuery::new()
                .tracks_matching(album_filter)
                .sort(album_sorts(sort))
                .limit(range_limit(range))
                .offset(range_offset(range)),
        )
        .await?;
    // The originals of the page's covers, for those without thumbnails.
    let local = library
        .local_files(groups.iter().filter_map(|album| album.cover_art.as_ref()))
        .await?;
    let ids: Vec<AlbumId> = groups.iter().map(|a| a.album_id.clone()).collect();
    let files = library.catalog.album_files(&ids).await?;
    let rows: Vec<AlbumRowViewModel> = groups
        .into_iter()
        .map(|album| {
            let id = album.album_id;
            AlbumRowViewModel {
                files: files.get(&id).copied().unwrap_or_default(),
                id,
                title: album.title,
                year: album_year(album.year),
                artist: album.artist_name.unwrap_or_default(),
                artwork_path: library.artwork_path_for_view(
                    album.cover_art.as_ref(),
                    local.path(album.cover_art.as_ref()),
                    ALBUM_ARTWORK_EDGE_PX,
                ),
            }
        })
        .collect();

    Ok(CatalogViewModel::Albums(AlbumsViewModel {
        filter: listing_filter(listing),
        total_count,
        library_is_empty,
        totals,
        sort: *sort,
        rail,
        visible_range: range.start..range.start + rows.len(),
        rows: rows.into(),
    }))
}

async fn artist_list_view(
    library: &Library,
    listing: &Listing,
    known: Option<Known>,
) -> AppResult<CatalogViewModel> {
    let filter = track_filter(&listing.selected_tags, listing.local_only);
    let range = &listing.range;
    let (totals, rail) = reuse(known, &Shown::Artists);
    let (totals, total_count) = match totals {
        Some(totals) => totals,
        None => (
            listing_totals(library, &filter).await?,
            library.catalog.count_artists(&filter).await?,
        ),
    };
    let rail = match rail {
        Some(rail) => rail,
        None => {
            let step = rail_step(total_count);
            let ticks = library.catalog.artist_rail(&filter, step).await?;
            ListingRail { step, ticks }
        }
    };
    let artists = library
        .catalog
        .artists(ArtistQuery {
            sort: vec![ArtistSort::Name],
            filter,
            limit: Some(range_limit(range)),
            offset: Some(range_offset(range)),
        })
        .await?;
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
        filter: listing_filter(listing),
        total_count,
        totals,
        rail,
        visible_range: range.start..range.start + rows.len(),
        rows: rows.into(),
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
    let year = album.as_ref().and_then(|album| album_year(album.year));
    let name = album.map(|album| album.title).unwrap_or_default();
    let artist_name = track_rows
        .first()
        .map(|track| track.artist_name.clone())
        .unwrap_or_default();
    let local = local_files(library, &track_rows).await?;
    let reported = reported_on(library, &track_rows, &local).await;
    let artwork_path = track_rows.iter().find_map(|track| {
        library.artwork_path_for_view(
            track.artwork_blob_id.as_ref(),
            local.path(track.artwork_blob_id.as_ref()),
            ALBUM_ARTWORK_EDGE_PX,
        )
    });
    let discs = album_discs(&track_rows);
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
        year,
        artwork_path,
        tracks,
        discs,
    }))
}

/// The year the catalog's `albums` view has, if it is one.
fn album_year(year: Option<i32>) -> Option<u32> {
    year.and_then(|year| u32::try_from(year).ok())
}

/// The discs of an album's `rows`, in order; none for an album of one disc.
fn album_discs(rows: &[CatalogTrackRow]) -> Vec<AlbumDiscViewModel> {
    let mut discs = Vec::<AlbumDiscViewModel>::new();
    for (index, row) in rows.iter().enumerate() {
        match discs.last_mut() {
            Some(disc) if disc.number == row.disc_number => disc.tracks.end = index + 1,
            _ => discs.push(AlbumDiscViewModel {
                number: row.disc_number,
                tracks: index..index + 1,
            }),
        }
    }
    if discs.len() < 2 {
        discs.clear();
    }
    discs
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
    let reported = reported_on(library, &tracks, &local).await;
    let album_ids: Vec<AlbumId> = tracks.iter().map(|t| t.album_id.clone()).collect();
    let album_files = library.catalog.album_files(&album_ids).await?;
    let files = library
        .catalog
        .artist_files(std::slice::from_ref(artist_id))
        .await?;
    let mut groups = Vec::<Vec<CatalogTrackRow>>::new();
    for track in tracks {
        match groups
            .iter_mut()
            .find(|group| group[0].album_id == track.album_id)
        {
            Some(group) => group.push(track),
            None => groups.push(vec![track]),
        }
    }
    let years: HashMap<AlbumId, Option<i32>> = library
        .catalog
        .album_groups(
            AlbumGroupQuery::new().tracks_matching(TrackFilter::artist(artist_id.clone())),
        )
        .await?
        .into_iter()
        .map(|album| (album.album_id, album.year))
        .collect();
    let mut albums = Vec::new();
    for rows in groups {
        let first = &rows[0];
        albums.push(AlbumViewModel {
            id: first.album_id.clone(),
            name: first.album_title.clone(),
            artist_name: first.artist_name.clone(),
            year: album_year(years.get(&first.album_id).copied().flatten()),
            artwork_path: library.artwork_path_for_view(
                first.artwork_blob_id.as_ref(),
                local.path(first.artwork_blob_id.as_ref()),
                ALBUM_ARTWORK_EDGE_PX,
            ),
            files: album_files
                .get(&first.album_id)
                .copied()
                .unwrap_or_default(),
            discs: album_discs(&rows),
            tracks: rows
                .into_iter()
                .map(|track| track_row_view(library, &local, failures, &reported, track))
                .collect(),
        });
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

fn track_sort_orders(sort: &[SortBy<TrackSortKey>]) -> Vec<TrackSortOrder> {
    sort.iter()
        .map(|by| {
            let key = match by.key {
                TrackSortKey::TagOrder => TrackSort::TagOrder,
                TrackSortKey::Title => TrackSort::Title,
                TrackSortKey::Artist => TrackSort::Artist,
                TrackSortKey::Album => TrackSort::Album,
                TrackSortKey::Year => TrackSort::Year,
                TrackSortKey::TrackNumber => TrackSort::TrackNumber,
                TrackSortKey::Duration => TrackSort::Duration,
            };
            TrackSortOrder::new(key, by.order == SortOrder::Up)
        })
        .collect()
}

fn album_sorts(sort: &[SortBy<AlbumSortKey>]) -> Vec<AlbumSortOrder> {
    sort.iter()
        .map(|by| {
            let key = match by.key {
                AlbumSortKey::Title => AlbumSort::Title,
                AlbumSortKey::Artist => AlbumSort::Artist,
                AlbumSortKey::Year => AlbumSort::Year,
            };
            AlbumSortOrder::new(key, by.order == SortOrder::Up)
        })
        .collect()
}

/// The length of the tracks matching `filter`, and the size of those whose
/// audio file this device reported having. From the library alone: reading
/// the device storage for every track would be too slow to do each time
/// files arrive.
async fn listing_totals(library: &Library, filter: &TrackFilter) -> AppResult<ListingTotals> {
    let files = library.catalog.track_files(filter).await?;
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

/// For each audio file of `rows` that is not on this device (`local`), the
/// other members that reported having it, read once per page: a file here
/// shows none, as no view uses them for it. A failure is logged and shows
/// none: the view does not depend on it.
async fn reported_on(
    library: &Library,
    rows: &[CatalogTrackRow],
    local: &LocalFiles,
) -> HashMap<BlobId, Vec<FileHolder>> {
    let blobs: Vec<BlobId> = rows
        .iter()
        .filter_map(|row| row.blob_id)
        .filter(|blob| local.may_be_elsewhere(blob))
        .collect();
    if blobs.is_empty() {
        return HashMap::new();
    }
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
        album: Some(track.album_title),
        track_number: track.track_number,
        disc_number: track.disc_number,
        year: track.year,
        artwork_path,
        duration_ms: duration_ms(track.duration_seconds),
        blob: track.blob_id,
        file,
        reported_on,
    }
}

/// The rows read for `range`: at most `MAX_ROWS`, whatever is asked.
fn range_limit(range: &Range<usize>) -> u32 {
    let rows = range.end.saturating_sub(range.start).min(MAX_ROWS);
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
        assert_eq!(range_limit(&(0..MAX_ROWS)), MAX_ROWS as u32);
        assert_eq!(range_limit(&(500..usize::MAX)), MAX_ROWS as u32);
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
