pub(crate) mod search;
pub(crate) mod tags;

use std::collections::HashMap;
use std::ops::Range;
use std::sync::Arc;

use tape_catalog::{CatalogTrackRow, RailSample, RailSampling};
use tape_core::{
    AlbumGroup, AlbumGroupQuery, AlbumId, ArtistId, ArtistLink, ArtistQuery, ArtistSort, BlobId,
    TagId, TrackFilter, TrackId, TrackQuery, TrackSort, TrackSortOrder, join_artist_names,
};

use crate::files::downloads::DownloadMarks;
use crate::state::app::AppState;
use crate::state::catalog_state::{CatalogState, Listing, Shown};
use crate::store::Library;
use crate::store::library::LocalFiles;
use crate::view_models::{sort_first, track_sort_first};
use crate::{
    AlbumDiscViewModel, AlbumRowViewModel, AlbumViewModel, AlbumsViewModel, AppResult,
    ArtistRowViewModel, ArtistViewModel, ArtistsViewModel, CatalogVersion, CatalogViewModel,
    FileHolder, ListingMetadata, ListingRail, ListingWindow, MAX_ROWS, Page, RAIL_TICKS, RailRow,
    TrackRowViewModel, TracksViewModel, default_album_sort, default_track_sort, duration_ms,
    tag_track_sort,
};
use crate::{
    CatalogCommand, DeviceSettings, GroupBy, Navigation, RequestType, Route, TagSelection,
};

/// Listing/search commands say what to show; session projections compute them.
/// Listening statistics are read once on request and published directly.
pub(crate) async fn handle(state: &AppState, command: CatalogCommand) -> AppResult<()> {
    match command {
        CatalogCommand::ShowListeningStats { range } => {
            crate::listening_stats::show(state, range).await?
        }
        CatalogCommand::ShowRanking => crate::ranking::show(state).await?,
        CatalogCommand::DecideDuel {
            left,
            right,
            outcome,
        } => crate::ranking::decide(state, left, right, outcome).await?,
        CatalogCommand::PreviewDuelTrack { track, at } => {
            crate::ranking::preview::play(state, track, at).await?
        }
        CatalogCommand::StopDuelPreview => crate::ranking::preview::stop(state).await,
        CatalogCommand::SearchPalette(text) => state.projections().search(text),
        CatalogCommand::RecordSearchHistory(item) => search::record_history(state, item).await?,
        CatalogCommand::ClearSearchHistory => search::clear_history(state).await?,
        CatalogCommand::Show(request) => show(state, request),
        CatalogCommand::SetLocalOnly(_) if state.remote.selected() => {}
        CatalogCommand::SetLocalOnly(local_only) => {
            state.update_catalog_state(|catalog| {
                let shown = catalog.library.shown.clone();
                catalog.show(shown, local_only);
            });
        }
        CatalogCommand::Push {
            version,
            stack,
            route,
            title,
            track,
        } => {
            let lists = matches!(route, Route::Tag(_) | Route::Listing(_));
            navigate(state, |navigation| {
                // A listing or tag the push adds starts at its top rows.
                let added = navigation.push(version, stack, route, title, track);
                !(added && lists && navigation.shown == Some(stack))
            })
        }
        CatalogCommand::Close { stack, entry } => navigate(state, |navigation| {
            navigation.close(stack, entry);
            true
        }),
        CatalogCommand::CloseAll(stack) => navigate(state, |navigation| {
            navigation.close_all(stack);
            true
        }),
        CatalogCommand::ShowStack(stack) => navigate(state, |navigation| {
            navigation.show(stack);
            true
        }),
        CatalogCommand::SortTracks { version, mut first } => {
            first.ascending |= first.sort == TrackSort::TagOrder;
            let next = state.update_catalog_state(|catalog| {
                if catalog.version != version {
                    return None;
                }
                let Shown::Tracks { selection, sort } = &catalog.library.shown else {
                    return None;
                };
                if first.sort == TrackSort::TagOrder
                    && !is_one_tag(selection.as_ref().map(TagSelection::ids))
                {
                    return None;
                }
                let selection = selection.clone();
                let sort = track_sort_first(first, sort);
                catalog.show(
                    Shown::Tracks {
                        selection: selection.clone(),
                        sort,
                    },
                    catalog.library.local_only,
                );
                Some((selection, sort))
            });
            if let Some((selection, sort)) = next {
                state.device.edit_settings(move |settings| {
                    settings.set_track_sort(selection.clone(), sort)
                });
            }
        }
        CatalogCommand::DeleteTracks(scope) => {
            crate::files::cleanup::delete_tracks(state, scope).await?
        }
        CatalogCommand::SortAlbums { version, first } => {
            let next = state.update_catalog_state(|catalog| {
                if catalog.version != version {
                    return None;
                }
                let Shown::Albums { sort } = &catalog.library.shown else {
                    return None;
                };
                let sort = sort_first(first, sort);
                catalog.show(Shown::Albums { sort }, catalog.library.local_only);
                Some(sort)
            });
            if let Some(sort) = next {
                state
                    .device
                    .edit_settings(move |settings| settings.all_music_album_sort = Some(sort));
            }
        }
        CatalogCommand::SetRange { version, range } => {
            state.update_catalog_state(|catalog| catalog.set_range(version, range));
        }
        CatalogCommand::RefreshLibrary => state.data_changed(),
    }
    Ok(())
}

/// The rows the core asks for when the UI did not say.
pub(crate) const FIRST_ROWS: Range<usize> = 0..MAX_ROWS;

/// Change the stacks; the listing follows the stack shown (ADR 0016), at the
/// window it was left with if `change` returns true, else at its top rows.
fn navigate(state: &AppState, change: impl FnOnce(&mut Navigation) -> bool) {
    let settings = state.device.settings.current();
    state.update_catalog_state(|catalog| {
        let restore = change(&mut catalog.navigation);
        catalog.follow_stack(restore, |request| shown(&settings, request));
    });
}

/// Whether the selection is exactly one tag: the only one a tag's order applies to.
fn is_one_tag(selected_tags: Option<&[TagId]>) -> bool {
    matches!(selected_tags, Some([_]))
}

fn show(state: &AppState, request: RequestType) {
    let settings = state.device.settings.current();
    let group = settings.all_music_group_by;
    let view = state
        .tags
        .read(|tags| resolve_tags(&request, &tags.tags, group))
        .unwrap_or(request);
    let shown = shown(&settings, view.clone());
    state.update_catalog_state(|catalog| {
        let local_only = catalog.library.local_only;
        catalog.show(shown, local_only);
    });
    if let RequestType::FullLibrary(next) = view
        && next != group
    {
        state
            .device
            .edit_settings(move |settings| settings.all_music_group_by = next);
    }
}

/// Resolve a selection whose tags have been removed.
fn resolve_tags(
    request: &RequestType,
    tags: &[crate::TagViewModel],
    group: GroupBy,
) -> Option<RequestType> {
    let selection = match request {
        RequestType::TagView(selection) => selection,
        RequestType::Home | RequestType::FullLibrary(_) => return None,
    };
    let mut ids = selection.ids().to_vec();
    ids.retain(|id| tags.iter().any(|tag| &tag.id == id));
    if ids.len() == selection.ids().len() {
        None
    } else if ids.is_empty() {
        Some(RequestType::FullLibrary(group))
    } else {
        Some(RequestType::TagView(TagSelection::new(ids)))
    }
}

pub(crate) fn shown(settings: &DeviceSettings, request: RequestType) -> Shown {
    match request {
        RequestType::Home => Shown::Home,
        RequestType::FullLibrary(GroupBy::Artist) => Shown::Artists,
        RequestType::FullLibrary(GroupBy::Album) => Shown::Albums {
            sort: settings
                .all_music_album_sort
                .unwrap_or_else(default_album_sort),
        },
        RequestType::FullLibrary(GroupBy::Track) => Shown::Tracks {
            selection: None,
            sort: settings
                .all_music_track_sort
                .unwrap_or_else(default_track_sort),
        },
        RequestType::TagView(selection) => Shown::Tracks {
            sort: settings
                .tag_sorts
                .get(&selection)
                .copied()
                .unwrap_or_else(|| {
                    if is_one_tag(Some(selection.ids())) {
                        tag_track_sort()
                    } else {
                        default_track_sort()
                    }
                }),
            selection: Some(selection),
        },
    }
}

/// The same tracks, whatever their order and the loaded page.
pub(crate) fn same_listing(before: &CatalogState, after: &CatalogState) -> bool {
    before.library.local_only == after.library.local_only
        && before.library.request() == after.library.request()
}

/// A previously published view of the same listing.
pub(crate) struct Known {
    pub(crate) view: CatalogViewModel,
    pub(crate) files_current: bool,
}

pub(crate) async fn join_task<T>(task: tokio::task::JoinHandle<T>) -> AppResult<T> {
    task.await
        .map_err(|error| crate::AppError::Failed(error.to_string()))
}

/// The tracks the catalog shows for `state`, all of them, in their order.
/// The albums and artists listings list their tracks in one fixed order.
/// The track listing takes the rows asked for; playback adds `local()`.
pub(crate) fn listing_tracks_query(state: &CatalogState) -> Option<TrackQuery> {
    Some(match &state.library.shown {
        Shown::Home => return None,
        Shown::Tracks { sort, .. } => library_tracks(&state.library, sort),
        Shown::Albums { .. } | Shown::Artists => TrackQuery::new()
            .filter(track_filter(None, state.library.local_only))
            .sort([
                TrackSort::Artist,
                TrackSort::Album,
                TrackSort::TrackNumber,
                TrackSort::Title,
            ]),
    })
}

pub(crate) fn collection_tracks(page: &Page) -> TrackQuery {
    match page {
        Page::Album(id) => album_tracks(id),
        Page::Artist(id) => artist_tracks(id),
    }
}

/// The ids of the tracks of these albums and artists, collection after
/// collection, each in its page's order and each once.
pub(crate) async fn collections_track_ids(
    state: &AppState,
    pages: &[Page],
) -> AppResult<Vec<TrackId>> {
    let mut seen = std::collections::HashSet::new();
    let mut ids = Vec::new();
    for page in pages {
        let page_ids = (state.library.catalog)
            .track_ids(collection_tracks(page))
            .await?;
        ids.extend(page_ids.into_iter().filter(|id| seen.insert(id.clone())));
    }
    Ok(ids)
}

pub(crate) fn album_tracks(id: &AlbumId) -> TrackQuery {
    TrackQuery::new()
        .filter(TrackFilter::album(id.clone()))
        .sort([TrackSort::TrackNumber, TrackSort::Title])
}

fn artist_tracks(id: &ArtistId) -> TrackQuery {
    TrackQuery::new()
        .filter(TrackFilter::artist(id.clone()))
        .sort_orders([
            TrackSortOrder::new(TrackSort::AlbumYear, false),
            TrackSortOrder::new(TrackSort::Album, true),
            TrackSortOrder::new(TrackSort::TrackNumber, true),
            TrackSortOrder::new(TrackSort::Title, true),
        ])
}

/// Tracks on this artist's own albums (where the artist is the album credit),
/// excluding guest appearances / featurings on other artists' albums.
pub(crate) fn artist_own_tracks(id: &ArtistId) -> TrackQuery {
    TrackQuery::new()
        .filter(TrackFilter::and(vec![
            TrackFilter::artist(id.clone()),
            TrackFilter::album_credit(id.clone()),
        ]))
        .sort_orders([
            TrackSortOrder::new(TrackSort::AlbumYear, false),
            TrackSortOrder::new(TrackSort::Album, true),
            TrackSortOrder::new(TrackSort::TrackNumber, true),
            TrackSortOrder::new(TrackSort::Title, true),
        ])
}

fn library_tracks(listing: &Listing, sort: &crate::TrackSortSpec) -> TrackQuery {
    // A remembered sort can outlive its tag, and the catalog refuses a
    // tag's order without exactly one tag.
    let one_tag = is_one_tag(listing.selected_tags());
    let mut orders = sort.to_vec();
    orders.retain(|order| one_tag || order.sort != TrackSort::TagOrder);
    TrackQuery::new()
        .filter(track_filter(listing.selected_tags(), listing.local_only))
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
/// `marks`: the files pending or failed in this session.
/// `known`: what the listing's view has that is known to be current.
/// `known_summary`: precomputed `(total_count, totals)` for the listing when
/// already up to date for the current data and file revisions.
pub(crate) async fn catalog_view(
    library: &Library,
    state: &CatalogState,
    marks: &DownloadMarks,
    known: Option<Known>,
    known_summary: Option<(usize, crate::ListingTotals)>,
) -> AppResult<CatalogViewModel> {
    log::debug!("loading catalog view {state:?}");
    let listing = &state.library;
    let version = state.version;
    let view = match &listing.shown {
        Shown::Home => CatalogViewModel::Home(crate::home::home_view(library, version).await?),
        Shown::Tracks { sort, .. } => {
            track_list_view(library, marks, version, listing, sort, known, known_summary).await?
        }
        Shown::Albums { sort } => album_list_view(library, version, listing, sort, known).await?,
        Shown::Artists => artist_list_view(library, version, listing, known).await?,
    };
    log::debug!("catalog view loaded {}", catalog_view_summary(&view));
    Ok(view)
}

/// Counts and totals depend on the filter; the rail also depends on the order.
async fn resolve_summary<F>(
    known: Option<&Known>,
    summary: impl FnOnce() -> F,
) -> AppResult<(usize, crate::ListingTotals)>
where
    F: Future<Output = AppResult<(usize, crate::ListingTotals)>>,
{
    let previous = known.and_then(|known| known.view.listing());
    let saved_totals = known
        .filter(|known| known.files_current)
        .and_then(|known| known.view.listing())
        .map(|metadata| metadata.totals);
    if let (Some(metadata), Some(totals)) = (previous, saved_totals) {
        return Ok((metadata.total_count, totals));
    }
    let (total_count, totals) = summary().await?;
    Ok((
        previous.map_or(total_count, |metadata| metadata.total_count),
        saved_totals.unwrap_or(totals),
    ))
}

fn build_metadata(
    version: CatalogVersion,
    listing: &Listing,
    total_count: usize,
    totals: crate::ListingTotals,
    known: Option<&Known>,
) -> ListingMetadata {
    let previous = known.and_then(|known| known.view.listing());
    let rail = previous
        .filter(|metadata| metadata.version == version)
        .map(|metadata| metadata.rail.clone())
        .unwrap_or_default();
    let limit = range_limit(&listing.range) as usize;
    let start = if listing.range.start >= total_count {
        total_count.saturating_sub(limit)
    } else {
        listing.range.start
    };
    ListingMetadata {
        availability: None,
        version,
        request: listing.request(),
        local_only: listing.local_only,
        total_count,
        totals,
        rail,
        visible_range: start..start.saturating_add(limit).min(total_count),
    }
}

/// Load a listing's metadata and window rows concurrently on a fresh open
/// (`cached` is `None`), falling back to overlapping window reuse when `cached`
/// is present.
async fn load_listing_window<Row, SummaryFut, RowsFut>(
    version: CatalogVersion,
    listing: &Listing,
    known: Option<&Known>,
    cached: Option<&ListingWindow<Row>>,
    previous: Option<&ListingWindow<Row>>,
    summary: impl FnOnce() -> SummaryFut,
    mut load_rows: impl FnMut(Range<usize>) -> RowsFut,
) -> AppResult<ListingWindow<Row>>
where
    Row: Clone,
    SummaryFut: Future<Output = AppResult<(usize, crate::ListingTotals)>>,
    RowsFut: Future<Output = AppResult<Vec<Row>>>,
{
    if cached.is_some() {
        let (total_count, totals) = resolve_summary(known, summary).await?;
        let metadata = build_metadata(version, listing, total_count, totals, known);
        return listing_window(metadata, cached, previous, load_rows).await;
    }

    let limit = range_limit(&listing.range) as usize;
    let requested = listing.range.start..listing.range.start.saturating_add(limit);
    let ((total_count, totals), fetched) = if requested.is_empty() {
        (resolve_summary(known, summary).await?, Vec::new())
    } else {
        tokio::try_join!(
            resolve_summary(known, summary),
            load_rows(requested.clone()),
        )?
    };
    let mut metadata = build_metadata(version, listing, total_count, totals, known);
    let rows: Arc<[Row]> = if metadata.visible_range.is_empty() {
        Arc::default()
    } else if metadata.visible_range.start == requested.start {
        fetched.into()
    } else {
        load_rows(metadata.visible_range.clone()).await?.into()
    };
    metadata.visible_range.end = metadata.visible_range.start + rows.len();
    let mut window = ListingWindow {
        metadata,
        rows,
        rail_rows: Arc::default(),
    };
    if let Some(previous) = previous
        && previous.metadata.version == window.metadata.version
    {
        window.rail_rows = previous.rail_rows.clone();
    }
    Ok(window)
}

fn cached_view(known: &Option<Known>, version: CatalogVersion) -> Option<&CatalogViewModel> {
    let known = known.as_ref()?;
    (known.files_current && known.view.version() == version).then_some(&known.view)
}

/// Reuse the overlap of two windows of the same listing. An empty overlap
/// takes the ordinary single-query path.
async fn load_window<Row: Clone, F>(
    mut metadata: ListingMetadata,
    cached: Option<&ListingWindow<Row>>,
    mut load: impl FnMut(Range<usize>) -> F,
) -> AppResult<ListingWindow<Row>>
where
    F: Future<Output = AppResult<Vec<Row>>>,
{
    let range = &metadata.visible_range;
    let rows = if let Some(window) = cached
        && window.metadata.visible_range == *range
    {
        window.rows.clone()
    } else if let Some(window) = cached
        && let previous = &window.metadata.visible_range
        && let start = range.start.max(previous.start)
        && let end = range.end.min(previous.end)
        && start < end
    {
        let mut rows = Vec::with_capacity(range.len());
        if range.start < start {
            rows.extend(load(range.start..start).await?);
        }
        rows.extend_from_slice(&window.rows[start - previous.start..end - previous.start]);
        if end < range.end {
            rows.extend(load(end..range.end).await?);
        }
        rows.into()
    } else if range.is_empty() {
        Arc::default()
    } else {
        load(range.clone()).await?.into()
    };
    metadata.visible_range.end = metadata.visible_range.start + rows.len();
    Ok(ListingWindow {
        metadata,
        rows,
        rail_rows: Arc::default(),
    })
}

/// The rows of `metadata`'s window, with the rail rows `previous` has for
/// the same version. The rail itself is loaded after the window is
/// published ([`with_rail`]): it does not hold the first rows.
async fn listing_window<Row: Clone, Rows>(
    metadata: ListingMetadata,
    cached: Option<&ListingWindow<Row>>,
    previous: Option<&ListingWindow<Row>>,
    rows: impl FnMut(Range<usize>) -> Rows,
) -> AppResult<ListingWindow<Row>>
where
    Rows: Future<Output = AppResult<Vec<Row>>>,
{
    let mut window = load_window(metadata, cached, rows).await?;
    if let Some(previous) = previous
        && previous.metadata.version == window.metadata.version
    {
        window.rail_rows = previous.rail_rows.clone();
    }
    Ok(window)
}

/// A rail row from before a tick: enough for the first line of a grid of up
/// to this many columns plus one to be complete when the tick is its last.
const RAIL_ROWS_BEFORE: usize = 8;

/// Whether `view` is a listing whose rail is not loaded yet.
pub(crate) fn needs_rail(view: &CatalogViewModel) -> bool {
    view.listing()
        .is_some_and(|metadata| metadata.total_count > 0 && metadata.rail.ticks.is_empty())
}

/// The rail ticks and either already-available in-memory rail rows (when the
/// window covers the whole listing) or the sampled ids to fetch in stage 2.
pub(crate) struct RailPlan {
    pub(crate) rail: ListingRail,
    pub(crate) ready_rows: Option<RailRows>,
    samples: Vec<RailSample>,
}

/// Preloaded display rows for each listing kind's rail ticks.
pub(crate) enum RailRows {
    Tracks(Arc<[RailRow<TrackRowViewModel>]>),
    Albums(Arc<[RailRow<AlbumRowViewModel>]>),
    Artists(Arc<[RailRow<ArtistRowViewModel>]>),
}

/// Stage 1 of the rail (ADR 0012): one ordered pass over the listing for the
/// tick labels and the sampled row ids. Publishing `RailPlan::rail` immediately
/// lets the UI render the rail before the heavier sampled display rows load.
pub(crate) async fn load_rail_ticks(
    library: &Library,
    state: &CatalogState,
    view: &CatalogViewModel,
    rows_after: usize,
) -> AppResult<Option<RailPlan>> {
    let Some(metadata) = view.listing() else {
        return Ok(None);
    };
    if !needs_rail(view) || view.version() != state.version {
        return Ok(None);
    }
    let total = metadata.total_count;
    let step = total.div_ceil(RAIL_TICKS);
    let rows_after = rows_after.max(1);
    let sampling = RailSampling {
        step,
        before: RAIL_ROWS_BEFORE,
        after: rows_after,
        tail_start: total.saturating_sub(rows_after) as i64,
    };
    let listing = &state.library;
    let samples = match (&listing.shown, view) {
        (Shown::Tracks { sort, .. }, CatalogViewModel::Tracks(_)) => {
            let query = library_tracks(listing, sort);
            library
                .catalog
                .track_rail(&query.filter, &query.sort, sampling)
                .await?
        }
        (Shown::Albums { sort }, CatalogViewModel::Albums(_)) => {
            let filter = track_filter(None, listing.local_only);
            library.catalog.album_rail(&filter, sort, sampling).await?
        }
        (Shown::Artists, CatalogViewModel::Artists(_)) => {
            let filter = track_filter(None, listing.local_only);
            library.catalog.artist_rail(&filter, sampling).await?
        }
        _ => return Ok(None),
    };
    let ticks = samples
        .iter()
        .filter(|sample| sample.index % step == 0)
        .map(|sample| sample.label.clone())
        .collect();
    let ready_rows = match view {
        CatalogViewModel::Tracks(view) => {
            rail_rows_from_window(&view.window, &samples).map(RailRows::Tracks)
        }
        CatalogViewModel::Albums(view) => {
            rail_rows_from_window(&view.window, &samples).map(RailRows::Albums)
        }
        CatalogViewModel::Artists(view) => {
            rail_rows_from_window(&view.window, &samples).map(RailRows::Artists)
        }
        CatalogViewModel::Home(_) => None,
    };
    Ok(Some(RailPlan {
        rail: ListingRail { step, ticks },
        ready_rows,
        samples,
    }))
}

/// Attach `rail` ticks to `view` without replacing its rows.
pub(crate) fn apply_rail_ticks(view: &mut CatalogViewModel, rail: ListingRail) {
    match view {
        CatalogViewModel::Tracks(view) => view.window.metadata.rail = rail,
        CatalogViewModel::Albums(view) => view.window.metadata.rail = rail,
        CatalogViewModel::Artists(view) => view.window.metadata.rail = rail,
        CatalogViewModel::Home(_) => {}
    }
}

/// Stage 2 of the rail (ADR 0012): load the display rows for the sampled ids
/// returned by [`load_rail_ticks`]. When the current window already holds the
/// whole listing, slices directly from memory without querying SQLite again.
pub(crate) async fn load_rail_rows(
    library: &Library,
    state: &CatalogState,
    marks: &DownloadMarks,
    view: &CatalogViewModel,
    plan: RailPlan,
) -> AppResult<Option<RailRows>> {
    if view.version() != state.version || plan.samples.is_empty() {
        return Ok(None);
    }
    let listing = &state.library;
    Ok(match (&listing.shown, view) {
        (Shown::Tracks { sort, .. }, CatalogViewModel::Tracks(view)) => {
            if let Some(in_memory) = rail_rows_from_window(&view.window, &plan.samples) {
                return Ok(Some(RailRows::Tracks(in_memory)));
            }
            let query = library_tracks(listing, sort);
            let ids = plan
                .samples
                .iter()
                .map(|sample| TrackId(sample.id.clone()))
                .collect();
            let mut sample = TrackQuery::new().filter(TrackFilter::Ids(ids));
            sample.sort = vec![TrackSortOrder::new(
                TrackSort::year_column(&query.sort),
                true,
            )];
            let rows = library.catalog.track_view_rows(sample).await?;
            let rows = rail_track_rows(library, marks, rows).await?;
            Some(RailRows::Tracks(assemble_rail_rows(
                plan.samples,
                rows,
                |row| &row.id.0,
            )))
        }
        (Shown::Albums { .. }, CatalogViewModel::Albums(view)) => {
            if let Some(in_memory) = rail_rows_from_window(&view.window, &plan.samples) {
                return Ok(Some(RailRows::Albums(in_memory)));
            }
            let ids: Vec<_> = plan
                .samples
                .iter()
                .map(|sample| AlbumId(sample.id.clone()))
                .collect();
            let groups = library.catalog.albums_by_ids(&ids).await?;
            let rows = album_rows(library, groups.into_values().collect()).await?;
            Some(RailRows::Albums(assemble_rail_rows(
                plan.samples,
                rows,
                |row| &row.id.0,
            )))
        }
        (Shown::Artists, CatalogViewModel::Artists(view)) => {
            if let Some(in_memory) = rail_rows_from_window(&view.window, &plan.samples) {
                return Ok(Some(RailRows::Artists(in_memory)));
            }
            let ids: Vec<_> = plan
                .samples
                .iter()
                .map(|sample| ArtistId(sample.id.clone()))
                .collect();
            let artists = library.catalog.artists_by_ids(&ids).await?;
            let rows = artist_rows(library, artists.into_values().collect()).await?;
            Some(RailRows::Artists(assemble_rail_rows(
                plan.samples,
                rows,
                |row| &row.id.0,
            )))
        }
        _ => None,
    })
}

/// Attach preloaded rail rows to `view` if it matches the listing kind.
pub(crate) fn apply_rail_rows(view: &mut CatalogViewModel, rows: RailRows) {
    match (view, rows) {
        (CatalogViewModel::Tracks(view), RailRows::Tracks(rows)) => view.window.rail_rows = rows,
        (CatalogViewModel::Albums(view), RailRows::Albums(rows)) => view.window.rail_rows = rows,
        (CatalogViewModel::Artists(view), RailRows::Artists(rows)) => view.window.rail_rows = rows,
        _ => {}
    }
}

/// When `window` already covers the whole listing, pick sampled rail rows from
/// its in-memory `rows` instead of issuing another SQL query.
fn rail_rows_from_window<Row: Clone>(
    window: &ListingWindow<Row>,
    samples: &[RailSample],
) -> Option<Arc<[RailRow<Row>]>> {
    let range = &window.metadata.visible_range;
    if range.start != 0 || window.rows.len() < window.metadata.total_count {
        return None;
    }
    let rows: Vec<RailRow<Row>> = samples
        .iter()
        .filter_map(|sample| {
            window.rows.get(sample.index).cloned().map(|row| RailRow {
                index: sample.index,
                row,
            })
        })
        .collect();
    Some(rows.into())
}

fn assemble_rail_rows<Row>(
    samples: Vec<RailSample>,
    rows: Vec<Row>,
    id: impl Fn(&Row) -> &str,
) -> Arc<[RailRow<Row>]> {
    let mut rows: HashMap<_, _> = rows
        .into_iter()
        .map(|row| (id(&row).to_owned(), row))
        .collect();
    let mut rail_rows = Vec::with_capacity(samples.len());
    for sample in samples {
        if let Some(row) = rows.remove(&sample.id) {
            rail_rows.push(RailRow {
                index: sample.index,
                row,
            });
        }
    }
    rail_rows.into()
}

/// The window `known` shows, if it is a listing of `window`'s kind.
fn previous_window<'a, Row>(
    known: &'a Option<Known>,
    window: impl FnOnce(&'a CatalogViewModel) -> Option<&'a ListingWindow<Row>>,
) -> Option<&'a ListingWindow<Row>> {
    known.as_ref().and_then(|known| window(&known.view))
}

async fn track_list_view(
    library: &Library,
    marks: &DownloadMarks,
    version: CatalogVersion,
    listing: &Listing,
    sort: &crate::TrackSortSpec,
    known: Option<Known>,
    known_summary: Option<(usize, crate::ListingTotals)>,
) -> AppResult<CatalogViewModel> {
    let query = library_tracks(listing, sort);
    let filter = query.filter.clone();
    let cached = match cached_view(&known, version) {
        Some(CatalogViewModel::Tracks(view)) => Some(&view.window),
        _ => None,
    };
    let previous = previous_window(&known, |view| match view {
        CatalogViewModel::Tracks(view) => Some(&view.window),
        _ => None,
    });
    let window = load_listing_window(
        version,
        listing,
        known.as_ref(),
        cached,
        previous,
        || async move {
            if let Some(summary) = known_summary {
                return Ok(summary);
            }
            Ok(library.catalog.track_listing_summary(&filter).await?)
        },
        |range| {
            let query = query
                .clone()
                .limit(range_limit(&range))
                .offset(range_offset(range.start));
            async move {
                let rows = library.catalog.track_view_rows(query).await?;
                track_rows(library, marks, rows).await
            }
        },
    )
    .await?;
    Ok(CatalogViewModel::Tracks(TracksViewModel {
        window,
        sort: *sort,
    }))
}

async fn album_list_view(
    library: &Library,
    version: CatalogVersion,
    listing: &Listing,
    sort: &crate::AlbumSortSpec,
    known: Option<Known>,
) -> AppResult<CatalogViewModel> {
    let filter = track_filter(None, listing.local_only);
    let summary_filter = filter.clone();
    let cached = match cached_view(&known, version) {
        Some(CatalogViewModel::Albums(view)) => Some(&view.window),
        _ => None,
    };
    let previous = previous_window(&known, |view| match view {
        CatalogViewModel::Albums(view) => Some(&view.window),
        _ => None,
    });
    let window = load_listing_window(
        version,
        listing,
        known.as_ref(),
        cached,
        previous,
        || async move {
            Ok(library
                .catalog
                .album_listing_summary(&summary_filter)
                .await?)
        },
        |range| {
            let query = AlbumGroupQuery::new()
                .tracks_matching(filter.clone())
                .sort(*sort)
                .limit(range_limit(&range))
                .offset(range_offset(range.start));
            async move {
                let groups = library.catalog.album_groups_with_files(query).await?;
                album_rows_with_files(library, groups).await
            }
        },
    )
    .await?;
    let library_is_empty = match known.as_ref().map(|known| &known.view) {
        Some(CatalogViewModel::Albums(view)) => view.library_is_empty,
        _ => {
            window.metadata.total_count == 0
                && library.catalog.count_tracks(TrackFilter::All).await? == 0
        }
    };
    Ok(CatalogViewModel::Albums(AlbumsViewModel {
        window,
        library_is_empty,
        sort: *sort,
    }))
}

/// `groups` with preloaded file counts as album rows, in their order.
async fn album_rows_with_files(
    library: &Library,
    groups: Vec<(AlbumGroup, crate::CollectionFiles)>,
) -> AppResult<Vec<AlbumRowViewModel>> {
    let local = library
        .local_files(
            groups
                .iter()
                .filter_map(|(album, _)| album.cover_art.as_ref()),
        )
        .await?;
    let mut artwork = library.artwork_lookup();
    Ok(groups
        .into_iter()
        .map(|(album, files)| AlbumRowViewModel {
            files,
            id: album.album_id,
            title: album.title,
            year: album_year(album.year),
            artist: album.artist_name.unwrap_or_default(),
            artwork: artwork.get(album.cover_art.as_ref(), &local),
        })
        .collect())
}

/// `groups` as album rows, in their order, with covers and file counts.
pub(crate) async fn album_rows(
    library: &Library,
    groups: Vec<AlbumGroup>,
) -> AppResult<Vec<AlbumRowViewModel>> {
    // The originals of the covers, for those without thumbnails.
    let ids: Vec<AlbumId> = groups.iter().map(|a| a.album_id.clone()).collect();
    let (local, files) = tokio::try_join!(
        library.local_files(groups.iter().filter_map(|album| album.cover_art.as_ref())),
        async { Ok(library.catalog.album_files(&ids).await?) },
    )?;
    let mut artwork = library.artwork_lookup();
    Ok(groups
        .into_iter()
        .map(|album| {
            let id = album.album_id;
            AlbumRowViewModel {
                files: files.get(&id).copied().unwrap_or_default(),
                id,
                title: album.title,
                year: album_year(album.year),
                artist: album.artist_name.unwrap_or_default(),
                artwork: artwork.get(album.cover_art.as_ref(), &local),
            }
        })
        .collect())
}

async fn artist_list_view(
    library: &Library,
    version: CatalogVersion,
    listing: &Listing,
    known: Option<Known>,
) -> AppResult<CatalogViewModel> {
    let filter = track_filter(None, listing.local_only);
    let summary_filter = filter.clone();
    let cached = match cached_view(&known, version) {
        Some(CatalogViewModel::Artists(view)) => Some(&view.window),
        _ => None,
    };
    let previous = previous_window(&known, |view| match view {
        CatalogViewModel::Artists(view) => Some(&view.window),
        _ => None,
    });
    let window = load_listing_window(
        version,
        listing,
        known.as_ref(),
        cached,
        previous,
        || async move {
            let (count, totals) = tokio::try_join!(
                library.catalog.count_artists(&summary_filter),
                library.catalog.listing_totals(&summary_filter),
            )?;
            Ok((count, totals))
        },
        |range| {
            let filter = filter.clone();
            async move {
                let artists = library
                    .catalog
                    .artists(ArtistQuery {
                        sort: vec![ArtistSort::Name],
                        filter,
                        limit: Some(range_limit(&range)),
                        offset: Some(range_offset(range.start)),
                    })
                    .await?;
                artist_rows(library, artists).await
            }
        },
    )
    .await?;
    Ok(CatalogViewModel::Artists(ArtistsViewModel { window }))
}

async fn artist_rows(
    library: &Library,
    artists: Vec<tape_core::Artist>,
) -> AppResult<Vec<ArtistRowViewModel>> {
    let ids: Vec<_> = artists.iter().map(|artist| artist.id.clone()).collect();
    let (files, images) = tokio::try_join!(
        library.catalog.artist_files(&ids),
        library.catalog.artist_images_by_ids(&ids),
    )?;
    if images.is_empty() {
        return Ok(artists
            .into_iter()
            .map(|artist| ArtistRowViewModel {
                files: files.get(&artist.id).copied().unwrap_or_default(),
                artwork: None,
                id: artist.id,
                name: artist.name,
            })
            .collect());
    }
    let local = library
        .local_files(images.values().filter_map(|imgs| imgs.image.as_ref()))
        .await?;
    let mut artwork = library.artwork_lookup();
    Ok(artists
        .into_iter()
        .map(|artist| {
            let blob = images.get(&artist.id).and_then(|imgs| imgs.image.as_ref());
            ArtistRowViewModel {
                files: files.get(&artist.id).copied().unwrap_or_default(),
                artwork: artwork.get(blob, &local),
                id: artist.id,
                name: artist.name,
            }
        })
        .collect())
}

pub(crate) async fn album_view(
    library: &Library,
    marks: &DownloadMarks,
    album_id: &AlbumId,
) -> AppResult<AlbumViewModel> {
    let track_rows = library
        .catalog
        .track_view_rows(album_tracks(album_id))
        .await?;
    let album = library.catalog.album(album_id).await?;
    let year = album.as_ref().and_then(|album| album_year(album.year));
    let artist_id = album.as_ref().and_then(|album| album.artist_id.clone());
    let (name, artist_name) = album
        .map(|album| (album.title, album.artist))
        .unwrap_or_default();
    let local = local_files(library, &track_rows).await?;
    let reported = reported_on(library, &track_rows, &local).await;
    let discs = album_discs(&track_rows);
    let (cover, artwork, tracks) = {
        let mut lookup = library.artwork_lookup();
        let (cover, artwork) = track_rows
            .iter()
            .find_map(|track| {
                let blob = track.artwork_blob_id.as_ref();
                lookup
                    .get(blob, &local)
                    .map(|artwork| (track.artwork_blob_id, artwork))
            })
            .unzip();
        let tracks = track_rows
            .into_iter()
            .map(|track| track_row_view(&mut lookup, &local, marks, &reported, track))
            .collect();
        (cover, artwork, tracks)
    };
    let files = library
        .catalog
        .album_files(std::slice::from_ref(album_id))
        .await?;

    Ok(AlbumViewModel {
        files: files.get(album_id).copied().unwrap_or_default(),
        id: album_id.clone(),
        name,
        artist_name,
        artist_id,
        year,
        artwork,
        cover: cover.flatten(),
        tracks,
        discs,
    })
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

pub(crate) async fn artist_view(
    library: &Library,
    marks: &DownloadMarks,
    artist_id: &ArtistId,
) -> AppResult<ArtistViewModel> {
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
    let artist_images = library
        .catalog
        .artist_images_by_ids(std::slice::from_ref(artist_id))
        .await?
        .remove(artist_id)
        .unwrap_or_default();
    let image = artist_images.image;
    let banner = artist_images.banner;
    let local_images = library
        .local_files(image.iter().chain(banner.iter()))
        .await?;
    let mut artwork = library.artwork_lookup();
    let avatar_artwork = artwork.get(image.as_ref(), &local_images);
    let banner_artwork = artwork.get(banner.as_ref(), &local_images);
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
    let mut albums = Vec::new();
    for rows in groups {
        let first = &rows[0];
        let cover = first.artwork_blob_id.as_ref();
        albums.push(AlbumViewModel {
            id: first.album_id.clone(),
            name: first.album_title.clone(),
            artist_name: first.artist_name.clone(),
            artist_id: first.artist_id.clone(),
            year: first.year,
            artwork: artwork.get(cover, &local),
            cover: first.artwork_blob_id,
            files: album_files
                .get(&first.album_id)
                .copied()
                .unwrap_or_default(),
            discs: album_discs(&rows),
            tracks: rows
                .into_iter()
                .map(|track| track_row_view(&mut artwork, &local, marks, &reported, track))
                .collect(),
        });
    }

    Ok(ArtistViewModel {
        image,
        avatar_artwork,
        banner,
        banner_artwork,
        files: files.get(artist_id).copied().unwrap_or_default(),
        id: artist_id.clone(),
        name,
        albums,
    })
}

/// The tracks of a library listing: the tag selection, narrowed by what is
/// on this device.
fn track_filter(selected_tags: Option<&[TagId]>, local_only: bool) -> TrackFilter {
    let filter = match selected_tags {
        None => TrackFilter::All,
        Some([]) => TrackFilter::has_no_tags(),
        Some([tag]) => TrackFilter::has_tag(tag.clone()),
        Some(tags) => TrackFilter::has_all_tags(tags.to_vec()),
    };
    if local_only {
        with_local(filter)
    } else {
        filter
    }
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

async fn track_rows(
    library: &Library,
    marks: &DownloadMarks,
    rows: Vec<CatalogTrackRow>,
) -> AppResult<Vec<TrackRowViewModel>> {
    let local = local_files(library, &rows).await?;
    let reported = reported_on(library, &rows, &local).await;
    let mut artwork = library.artwork_lookup();
    Ok(rows
        .into_iter()
        .map(|track| track_row_view(&mut artwork, &local, marks, &reported, track))
        .collect())
}

/// Rail drag previews only display metadata, cover, and local/remote status;
/// skipping `file_holders_among` avoids querying remote holders for ~1,600 rows.
async fn rail_track_rows(
    library: &Library,
    marks: &DownloadMarks,
    rows: Vec<CatalogTrackRow>,
) -> AppResult<Vec<TrackRowViewModel>> {
    let local = local_files(library, &rows).await?;
    let reported = HashMap::new();
    let mut artwork = library.artwork_lookup();
    Ok(rows
        .into_iter()
        .map(|track| track_row_view(&mut artwork, &local, marks, &reported, track))
        .collect())
}

/// For each audio file absent from this device, the other members reporting it.
async fn reported_on(
    library: &Library,
    rows: &[CatalogTrackRow],
    local: &LocalFiles,
) -> HashMap<BlobId, Vec<FileHolder>> {
    let blobs = rows
        .iter()
        .filter_map(|row| row.blob_id)
        .filter(|blob| local.may_be_elsewhere(blob))
        .collect();
    reported_for(library, blobs).await
}

async fn reported_for(
    library: &Library,
    mut blobs: Vec<BlobId>,
) -> HashMap<BlobId, Vec<FileHolder>> {
    blobs.sort_unstable_by_key(|blob| blob.0);
    blobs.dedup();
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
    artwork: &mut crate::store::library::ArtworkLookup<'_>,
    local: &LocalFiles,
    marks: &DownloadMarks,
    reported: &HashMap<BlobId, Vec<FileHolder>>,
    track: CatalogTrackRow,
) -> TrackRowViewModel {
    let reported_on = track
        .blob_id
        .as_ref()
        .filter(|blob| local.may_be_elsewhere(blob))
        .and_then(|blob| reported.get(blob))
        .cloned()
        .unwrap_or_default();
    let file = local.file_status(track.blob_id.as_ref(), marks);
    let cover = track.artwork_blob_id.as_ref();
    let artwork = artwork.get(cover, local);
    let (artist, artist_line) =
        credit_lines(track.artist_name, track.artist_id.as_ref(), &track.artists);
    TrackRowViewModel {
        id: track.track_id,
        title: track.title,
        artist,
        artist_line,
        artist_id: track.artist_id,
        artists: track.artists,
        album: Some(track.album_title),
        album_id: Some(track.album_id),
        track_number: track.track_number,
        disc_number: track.disc_number,
        year: track.year,
        artwork,
        duration_ms: Some(duration_ms(track.duration_seconds)),
        listen_count: track.listen_count,
        rating: track.elo.map(|elo| elo.rating),
        size_bytes: track.blob_size_bytes,
        blob: track.blob_id,
        file,
        reported_on,
    }
}

/// A row's `artist` and `artist_line` (see [`TrackRowViewModel`]) from its
/// album credit and its artists.
fn credit_lines(
    credit: String,
    credit_id: Option<&ArtistId>,
    artists: &[ArtistLink],
) -> (String, String) {
    let others: Vec<&str> = artists
        .iter()
        .filter(|artist| Some(&artist.id) != credit_id)
        .map(|artist| artist.name.as_str())
        .collect();
    if credit_id.is_none() || others.is_empty() {
        return (credit, String::new());
    }
    let names: Vec<&str> = artists.iter().map(|artist| artist.name.as_str()).collect();
    let all = join_artist_names(&names);
    if others.len() < artists.len() {
        // The credit first: the line starts with the name lists sort by.
        let credit_first: Vec<&str> = std::iter::once(credit.as_str()).chain(others).collect();
        (join_artist_names(&credit_first), all)
    } else {
        (format!("{credit} · {all}"), all)
    }
}

/// The rows read for `range`: at most `MAX_ROWS`, whatever is asked.
fn range_limit(range: &Range<usize>) -> u32 {
    let rows = range.end.saturating_sub(range.start).min(MAX_ROWS);
    u32::try_from(rows).unwrap_or(u32::MAX)
}

fn range_offset(start: usize) -> u32 {
    u32::try_from(start).unwrap_or(u32::MAX)
}

fn catalog_view_summary(view: &CatalogViewModel) -> String {
    match view {
        CatalogViewModel::Home(_) => "home".to_owned(),
        CatalogViewModel::Tracks(view) => format!("tracks rows={}", view.window.rows.len()),
        CatalogViewModel::Albums(view) => format!("albums rows={}", view.window.rows.len()),
        CatalogViewModel::Artists(view) => format!("artists rows={}", view.window.rows.len()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn credit_lines_start_with_the_credit_and_join_as_the_player() {
        let link = |name: &str| ArtistLink {
            id: ArtistId(name.to_lowercase()),
            name: name.to_owned(),
        };
        let lines = |credit: &str, artists: &[&str]| {
            let artists: Vec<_> = artists.iter().map(|name| link(name)).collect();
            credit_lines(credit.to_owned(), Some(&link(credit).id), &artists)
        };
        assert_eq!(lines("A", &["A"]), ("A".into(), String::new()));
        assert_eq!(lines("A", &["A", "B"]), ("A & B".into(), "A & B".into()));
        assert_eq!(
            lines("A", &["B", "A", "C"]),
            ("A, B & C".into(), "B, A & C".into())
        );
        assert_eq!(
            lines("Various Artists", &["B", "C"]),
            ("Various Artists · B & C".into(), "B & C".into())
        );
    }

    #[test]
    fn a_view_reads_at_most_max_track_rows() {
        assert_eq!(range_limit(&(10..20)), 10);
        assert_eq!(range_limit(&(0..MAX_ROWS)), MAX_ROWS as u32);
        assert_eq!(range_limit(&(500..usize::MAX)), MAX_ROWS as u32);
        assert_eq!(range_limit(&Range { start: 20, end: 10 }), 0);
    }

    #[tokio::test]
    async fn overlapping_windows_read_only_the_uncovered_rows() {
        let cached = ListingWindow {
            metadata: ListingMetadata {
                visible_range: 2..5,
                ..Default::default()
            },
            rows: Arc::from([2, 3, 4]),
            rail_rows: Arc::default(),
        };
        let mut requested = Vec::new();
        let metadata = ListingMetadata {
            visible_range: 1..7,
            ..Default::default()
        };
        let window = load_window(metadata, Some(&cached), |range| {
            requested.push(range.clone());
            std::future::ready(Ok(range.collect()))
        })
        .await
        .unwrap();
        assert_eq!(requested, [1..2, 5..7]);
        assert_eq!(&*window.rows, &[1, 2, 3, 4, 5, 6]);
        assert_eq!(window.metadata.visible_range, 1..7);
    }

    #[test]
    fn local_only_combines_with_tags() {
        assert_eq!(track_filter(None, false), TrackFilter::All);
        assert_eq!(track_filter(None, true), TrackFilter::local());
        let tags = Some(vec![TagId::from("tag:jazz")]);
        assert_eq!(
            track_filter(tags.as_deref(), true),
            TrackFilter::and(vec![
                TrackFilter::has_tag(TagId::from("tag:jazz")),
                TrackFilter::local(),
            ])
        );
        let tags = Some(vec![TagId::from("tag:jazz"), TagId::from("tag:rock")]);
        assert_eq!(
            track_filter(tags.as_deref(), false),
            TrackFilter::has_all_tags(vec![TagId::from("tag:jazz"), TagId::from("tag:rock")])
        );
    }
}
