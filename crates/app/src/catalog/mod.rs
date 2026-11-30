pub(crate) mod search;
pub(crate) mod tags;

use std::collections::HashMap;
use std::ops::Range;
use std::sync::Arc;

use tape_catalog::CatalogTrackRow;
use tape_core::{
    AlbumGroup, AlbumGroupQuery, AlbumId, ArtistId, ArtistQuery, ArtistSort, BlobId, TagId,
    TrackFilter, TrackId, TrackQuery, TrackSort,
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
    FileHolder, ListingMetadata, ListingRail, ListingWindow, MAX_ROWS, Page, RAIL_TICKS,
    TrackRowViewModel, TracksViewModel, default_album_sort, default_track_sort, duration_ms,
    tag_track_sort,
};
use crate::{CatalogCommand, DeviceSettings, GroupBy, RequestType, TagSelection};

/// Listing/search commands say what to show; session projections compute them.
/// Listening statistics are read once on request and published directly.
pub(crate) async fn handle(state: &AppState, command: CatalogCommand) -> AppResult<()> {
    match command {
        CatalogCommand::ShowListeningStats { period, back } => {
            crate::listening_stats::show(state, period, back).await?
        }
        CatalogCommand::SearchPalette(text) => state.projections().search(text),
        CatalogCommand::RecordSearchHistory(item) => search::record_history(state, item).await?,
        CatalogCommand::ClearSearchHistory => search::clear_history(state).await?,
        CatalogCommand::Show(request) => show(state, request).await?,
        CatalogCommand::SetLocalOnly(local_only) => {
            state.update_catalog_state(|catalog| {
                let shown = catalog.library.shown.clone();
                catalog.show(shown, local_only);
            });
        }
        CatalogCommand::ShowInPanel(page) => {
            state.update_catalog_state(|catalog| catalog.show_in_panel(page));
        }
        CatalogCommand::HidePanel => state.update_catalog_state(CatalogState::hide_panel),
        CatalogCommand::SortTracks { version, mut first } => {
            first.ascending |= first.sort == TrackSort::TagOrder;
            let next = state.catalog_state.read(|catalog| {
                if catalog.page.is_some() || catalog.version != version {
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
                Some((
                    selection.clone(),
                    track_sort_first(first, sort),
                    catalog.library.local_only,
                ))
            });
            if let Some((selection, sort, local_only)) = next {
                state
                    .device
                    .update_settings(|settings| settings.set_track_sort(selection.clone(), sort))
                    .await?;
                state.update_catalog_state(|catalog| {
                    if catalog.page.is_none() && catalog.version == version {
                        catalog.show(Shown::Tracks { selection, sort }, local_only);
                    }
                });
            }
        }
        CatalogCommand::DeleteTracks(scope) => {
            crate::files::cleanup::delete_tracks(state, scope).await?
        }
        CatalogCommand::SortAlbums { version, first } => {
            let next = state.catalog_state.read(|catalog| {
                if catalog.page.is_some() || catalog.version != version {
                    return None;
                }
                let Shown::Albums { sort } = &catalog.library.shown else {
                    return None;
                };
                Some((sort_first(first, sort), catalog.library.local_only))
            });
            if let Some((sort, local_only)) = next {
                state
                    .device
                    .update_settings(|settings| settings.all_music_album_sort = Some(sort))
                    .await?;
                state.update_catalog_state(|catalog| {
                    if catalog.page.is_none() && catalog.version == version {
                        catalog.show(Shown::Albums { sort }, local_only);
                    }
                });
            }
        }
        CatalogCommand::OpenAlbum(id) => {
            state.update_catalog_state(|catalog| catalog.open(Page::Album(id)));
        }
        CatalogCommand::OpenArtist(id) => {
            state.update_catalog_state(|catalog| catalog.open(Page::Artist(id)));
        }
        CatalogCommand::ClosePage => state.update_catalog_state(CatalogState::close_page),
        CatalogCommand::SetRange { version, range } => {
            state.update_catalog_state(|catalog| catalog.set_range(version, range));
        }
        CatalogCommand::RefreshLibrary => state.data_changed(),
    }
    Ok(())
}

/// The rows the core asks for when the UI did not say.
pub(crate) const FIRST_ROWS: Range<usize> = 0..MAX_ROWS;

/// Whether the selection is exactly one tag: the only one a tag's order applies to.
fn is_one_tag(selected_tags: Option<&[TagId]>) -> bool {
    matches!(selected_tags, Some([_]))
}

async fn show(state: &AppState, request: RequestType) -> AppResult<()> {
    let settings = &state.device.settings;
    let group = settings.read(|settings| settings.all_music_group_by);
    let view = state
        .tags
        .read(|tags| resolve_tags(&request, &tags.tags, group))
        .unwrap_or(request);
    if let RequestType::FullLibrary(next) = view
        && next != group
    {
        state
            .device
            .update_settings(|settings| settings.all_music_group_by = next)
            .await?;
    }
    let shown = settings.read(|settings| shown(settings, view));
    state.update_catalog_state(|catalog| {
        let local_only = catalog.library.local_only;
        catalog.show(shown, local_only);
    });
    Ok(())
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

pub(crate) const TRACK_ARTWORK_EDGE_PX: u32 = 64;
pub(crate) const ALBUM_ARTWORK_EDGE_PX: u32 = 256;
/// An album page shows its cover large.
const ALBUM_PAGE_ARTWORK_EDGE_PX: u32 = 512;
/// A tag's picture is shown large on its page (the phone's is 60% of the
/// screen's width), and tags are few: the same edge as an album page's.
pub(crate) const TAG_ARTWORK_EDGE_PX: u32 = 512;

/// The same tracks, whatever their order and the loaded page.
pub(crate) fn same_listing(before: &CatalogState, after: &CatalogState) -> bool {
    before.page == after.page
        && before.library.local_only == after.library.local_only
        && before.library.request() == after.library.request()
}

/// What a listing's view has that its other views of the same tracks reuse.
#[derive(Debug, Clone)]
pub(crate) struct Known {
    metadata: ListingMetadata,
    library_is_empty: bool,
}

pub(crate) fn known_of(view: &CatalogViewModel) -> Option<Known> {
    Some(Known {
        metadata: view.listing()?.clone(),
        library_is_empty: matches!(view, CatalogViewModel::Albums(view) if view.library_is_empty),
    })
}

/// The tracks the catalog shows for `state`, all of them, in their order.
/// The albums and artists listings list their tracks in one fixed order.
/// The track listing takes the rows asked for; playback adds `local()`.
pub(crate) fn listing_tracks_query(state: &CatalogState) -> Option<TrackQuery> {
    Some(match (&state.page, &state.library.shown) {
        (Some(page), _) => collection_tracks(page),
        (None, Shown::Home) => return None,
        (None, Shown::Tracks { sort, .. }) => library_tracks(&state.library, sort),
        (None, Shown::Albums { .. } | Shown::Artists) => TrackQuery::new()
            .filter(track_filter(None, state.library.local_only))
            .sort([
                TrackSort::Artist,
                TrackSort::Album,
                TrackSort::TrackNumber,
                TrackSort::Title,
            ]),
    })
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
        .sort([
            TrackSort::AlbumYear,
            TrackSort::Album,
            TrackSort::TrackNumber,
            TrackSort::Title,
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
pub(crate) async fn catalog_view(
    library: &Library,
    state: &CatalogState,
    marks: &DownloadMarks,
    known: Option<Known>,
) -> AppResult<CatalogViewModel> {
    log::debug!("loading catalog view {state:?}");
    let listing = &state.library;
    let version = state.version;
    let view = match (&state.page, &listing.shown) {
        (Some(Page::Album(id)), _) => CatalogViewModel::Album {
            version,
            album: album_view(library, marks, id).await?,
        },
        (Some(Page::Artist(id)), _) => CatalogViewModel::Artist {
            version,
            artist: artist_view(library, marks, id).await?,
        },
        (None, Shown::Home) => {
            CatalogViewModel::Home(crate::home::home_view(library, version).await?)
        }
        (None, Shown::Tracks { sort, .. }) => {
            track_list_view(library, marks, version, listing, sort, known).await?
        }
        (None, Shown::Albums { sort }) => {
            album_list_view(library, version, listing, sort, known).await?
        }
        (None, Shown::Artists) => artist_list_view(library, version, listing, known).await?,
    };
    log::debug!("catalog view loaded {}", catalog_view_summary(&view));
    Ok(view)
}

/// Counts and totals depend on the filter; the rail also depends on the order.
async fn listing_metadata<F>(
    library: &Library,
    version: CatalogVersion,
    listing: &Listing,
    filter: &TrackFilter,
    count: impl Future<Output = Result<usize, tape_catalog::CatalogError>>,
    read_rail: impl FnOnce(usize) -> F,
    known: Option<Known>,
) -> AppResult<ListingMetadata>
where
    F: Future<Output = Result<Vec<Option<crate::SortValue>>, tape_catalog::CatalogError>>,
{
    let (mut metadata, reuse_rail) = match known {
        Some(known) => {
            let reuse = known.metadata.version == version;
            (known.metadata, reuse)
        }
        None => (
            ListingMetadata {
                total_count: count.await?,
                totals: library.catalog.listing_totals(filter).await?,
                ..Default::default()
            },
            false,
        ),
    };
    if !reuse_rail {
        let step = metadata.total_count.div_ceil(RAIL_TICKS).max(1);
        metadata.rail = ListingRail {
            step,
            ticks: read_rail(step).await?,
        };
    }
    metadata.version = version;
    metadata.request = listing.request();
    metadata.local_only = listing.local_only;
    let limit = range_limit(&listing.range) as usize;
    let start = if metadata.total_count == 0 {
        0
    } else if listing.range.start >= metadata.total_count {
        metadata.total_count.saturating_sub(limit)
    } else {
        listing.range.start
    };
    metadata.visible_range = start..start;
    Ok(metadata)
}

fn listing_window<Row>(mut metadata: ListingMetadata, rows: Arc<[Row]>) -> ListingWindow<Row> {
    metadata.visible_range.end += rows.len();
    ListingWindow { metadata, rows }
}

async fn track_list_view(
    library: &Library,
    marks: &DownloadMarks,
    version: CatalogVersion,
    listing: &Listing,
    sort: &crate::TrackSortSpec,
    known: Option<Known>,
) -> AppResult<CatalogViewModel> {
    let query = library_tracks(listing, sort);
    let range = &listing.range;
    let metadata = listing_metadata(
        library,
        version,
        listing,
        &query.filter,
        library.catalog.count_tracks(query.filter.clone()),
        |step| library.catalog.track_rail(&query.filter, &query.sort, step),
        known,
    )
    .await?;
    let rows = library
        .catalog
        .track_view_rows(
            query
                .limit(range_limit(range))
                .offset(range_offset(metadata.visible_range.start)),
        )
        .await?;
    let local = local_files(library, &rows).await?;
    let reported = reported_on(library, &rows, &local).await;
    let rows = rows
        .into_iter()
        .map(|track| track_row_view(library, &local, marks, &reported, track))
        .collect();

    Ok(CatalogViewModel::Tracks(TracksViewModel {
        window: listing_window(metadata, rows),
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
    let album_filter = track_filter(None, listing.local_only);
    let range = &listing.range;
    let was_empty = known.as_ref().map(|known| known.library_is_empty);
    let metadata = listing_metadata(
        library,
        version,
        listing,
        &album_filter,
        library.catalog.count_album_groups(&album_filter),
        |step| library.catalog.album_rail(&album_filter, sort, step),
        known,
    )
    .await?;
    let library_is_empty = match was_empty {
        Some(empty) => empty,
        None => {
            metadata.total_count == 0 && library.catalog.count_tracks(TrackFilter::All).await? == 0
        }
    };
    let groups = library
        .catalog
        .album_groups(
            AlbumGroupQuery::new()
                .tracks_matching(album_filter)
                .sort(*sort)
                .limit(range_limit(range))
                .offset(range_offset(metadata.visible_range.start)),
        )
        .await?;
    let rows = album_rows(library, groups).await?.into();

    Ok(CatalogViewModel::Albums(AlbumsViewModel {
        window: listing_window(metadata, rows),
        library_is_empty,
        sort: *sort,
    }))
}

/// `groups` as album rows, in their order, with covers and file counts.
pub(crate) async fn album_rows(
    library: &Library,
    groups: Vec<AlbumGroup>,
) -> AppResult<Vec<AlbumRowViewModel>> {
    // The originals of the covers, for those without thumbnails.
    let local = library
        .local_files(groups.iter().filter_map(|album| album.cover_art.as_ref()))
        .await?;
    let ids: Vec<AlbumId> = groups.iter().map(|a| a.album_id.clone()).collect();
    let files = library.catalog.album_files(&ids).await?;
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
                artwork_path: library.artwork_path_for_view(
                    album.cover_art.as_ref(),
                    local.path(album.cover_art.as_ref()),
                    ALBUM_ARTWORK_EDGE_PX,
                ),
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
    let range = &listing.range;
    let metadata = listing_metadata(
        library,
        version,
        listing,
        &filter,
        library.catalog.count_artists(&filter),
        |step| library.catalog.artist_rail(&filter, step),
        known,
    )
    .await?;
    let artists = library
        .catalog
        .artists(ArtistQuery {
            sort: vec![ArtistSort::Name],
            filter,
            limit: Some(range_limit(range)),
            offset: Some(range_offset(metadata.visible_range.start)),
        })
        .await?;
    let ids: Vec<ArtistId> = artists.iter().map(|artist| artist.id.clone()).collect();
    let files = library.catalog.artist_files(&ids).await?;
    let rows = artists
        .into_iter()
        .map(|artist| ArtistRowViewModel {
            files: files.get(&artist.id).copied().unwrap_or_default(),
            id: artist.id,
            name: artist.name,
        })
        .collect();

    Ok(CatalogViewModel::Artists(ArtistsViewModel {
        window: listing_window(metadata, rows),
    }))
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
    let name = album.map(|album| album.title).unwrap_or_default();
    let artist_name = track_rows
        .first()
        .map(|track| track.artist_name.clone())
        .unwrap_or_default();
    let local = local_files(library, &track_rows).await?;
    let reported = reported_on(library, &track_rows, &local).await;
    let (cover, artwork_path) = track_rows
        .iter()
        .find_map(|track| {
            library
                .artwork_path_for_view(
                    track.artwork_blob_id.as_ref(),
                    local.path(track.artwork_blob_id.as_ref()),
                    ALBUM_PAGE_ARTWORK_EDGE_PX,
                )
                .map(|path| (track.artwork_blob_id, path))
        })
        .unzip();
    let discs = album_discs(&track_rows);
    let tracks = track_rows
        .into_iter()
        .map(|track| track_row_view(library, &local, marks, &reported, track))
        .collect();
    let files = library
        .catalog
        .album_files(std::slice::from_ref(album_id))
        .await?;

    Ok(AlbumViewModel {
        files: files.get(album_id).copied().unwrap_or_default(),
        id: album_id.clone(),
        name,
        artist_name,
        year,
        artwork_path,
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
            cover: first.artwork_blob_id,
            files: album_files
                .get(&first.album_id)
                .copied()
                .unwrap_or_default(),
            discs: album_discs(&rows),
            tracks: rows
                .into_iter()
                .map(|track| track_row_view(library, &local, marks, &reported, track))
                .collect(),
        });
    }

    Ok(ArtistViewModel {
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
    marks: &DownloadMarks,
    reported: &HashMap<BlobId, Vec<FileHolder>>,
    track: CatalogTrackRow,
) -> TrackRowViewModel {
    let reported_on = track
        .blob_id
        .as_ref()
        .and_then(|blob| reported.get(blob))
        .cloned()
        .unwrap_or_default();
    let file = local.file_status(track.blob_id.as_ref(), marks);
    let cover_path = local.path(track.artwork_blob_id.as_ref());
    let artwork_path = library.artwork_path_for_view(
        track.artwork_blob_id.as_ref(),
        cover_path.clone(),
        TRACK_ARTWORK_EDGE_PX,
    );
    TrackRowViewModel {
        id: track.track_id,
        title: track.title,
        artist: track.artist_name,
        artist_id: track.artist_id,
        album: Some(track.album_title),
        album_id: Some(track.album_id),
        track_number: track.track_number,
        disc_number: track.disc_number,
        year: track.year,
        artwork_path,
        cover_path,
        duration_ms: Some(duration_ms(track.duration_seconds)),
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

fn range_offset(start: usize) -> u32 {
    u32::try_from(start).unwrap_or(u32::MAX)
}

fn catalog_view_summary(view: &CatalogViewModel) -> String {
    match view {
        CatalogViewModel::Home(_) => "home".to_owned(),
        CatalogViewModel::Tracks(view) => format!("tracks rows={}", view.window.rows.len()),
        CatalogViewModel::Albums(view) => format!("albums rows={}", view.window.rows.len()),
        CatalogViewModel::Album { album, .. } => format!("album tracks={}", album.tracks.len()),
        CatalogViewModel::Artists(view) => format!("artists rows={}", view.window.rows.len()),
        CatalogViewModel::Artist { artist, .. } => {
            let tracks: usize = artist.albums.iter().map(|album| album.tracks.len()).sum();
            format!("artist albums={} tracks={}", artist.albums.len(), tracks)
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
