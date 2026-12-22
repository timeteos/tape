//! The catalog, tags and search views are projections: each is computed from
//! what the library holds and from what the UI asked to see, by a task of
//! the session, never by the command that changed one of them.
//!
//! A command changes the state (`CatalogState`, the text searched) or the
//! library's data, says so here, and returns: the controller is free for the
//! next command while the queries run. A task computes for the latest
//! request only, and a change made while it computes makes it compute
//! again, so the view published last is never older than the last change.
//! Files arriving or leaving (downloads, deletions) are shown at most once
//! every [`FILES_EVERY`]: the other changes are computed at once.

use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::Duration;

use tape_core::{AlbumId, TrackFilter, TrackQuery};
use tokio::sync::Notify;

use crate::catalog::{self, search, tags};
use crate::files::downloads::DownloadMarks;
use crate::state::app::AppState;
use crate::state::catalog_state::CatalogState;
use crate::{AppResult, Detail, DetailViewModel, Entry, EntryId, Navigation, Route};

struct SearchWork {
    /// A new search query to run, until the search task takes it.
    query: Option<String>,
    /// Search the text shown again, and reload the recent history: what they
    /// show (a file now on this device) changed.
    refresh: bool,
}

impl Default for SearchWork {
    fn default() -> Self {
        Self {
            query: None,
            // Load initial search history when the session starts.
            refresh: true,
        }
    }
}

enum NextSearch {
    Query(String),
    Refresh,
}

/// The catalog and tags views follow files changing at most this often.
const FILES_EVERY: Duration = Duration::from_secs(1);

#[derive(Default)]
pub(crate) struct Projections {
    library: Notify,
    /// A change other than files arriving or leaving waits: the views are
    /// computed at once.
    urgent: AtomicBool,
    /// Advances on plays and duels while Home or tracks are shown.
    track_stats: AtomicU64,
    /// How many times the library's data changed.
    data: AtomicU64,
    files: AtomicU64,
    /// What the catalog and detail views show.
    /// Only [`compute_library`] reads and writes it, one call at a time.
    shown: Mutex<Option<Shown>>,
    /// Data and file revisions for which the tag list succeeded.
    tags_shown: Mutex<Option<(u64, u64)>>,
    search: Notify,
    search_work: Mutex<SearchWork>,
}

impl Projections {
    pub(crate) fn availability_revision(&self) -> (u64, u64) {
        (
            self.data.load(Ordering::Acquire),
            self.files.load(Ordering::Acquire),
        )
    }
    /// What the catalog should show changed (`CatalogState`).
    pub(crate) fn query_changed(&self) {
        self.urgent.store(true, Ordering::Release);
        self.library.notify_one();
    }

    /// The library's tracks or tags changed.
    pub(crate) fn data_changed(&self) {
        self.data.fetch_add(1, Ordering::Release);
        self.urgent.store(true, Ordering::Release);
        self.library.notify_one();
        self.refresh_search();
    }

    pub(crate) fn files_changed(&self) {
        self.files.fetch_add(1, Ordering::Release);
        self.library.notify_one();
        self.refresh_search();
    }

    pub(crate) fn track_stats_changed(&self) {
        self.track_stats.fetch_add(1, Ordering::Release);
        self.urgent.store(true, Ordering::Release);
        self.library.notify_one();
    }

    /// Search this text; a text not searched yet is replaced.
    pub(crate) fn search(&self, text: String) {
        let mut work = lock(&self.search_work);
        work.query = Some(text);
        work.refresh = false;
        drop(work);
        self.search.notify_one();
    }

    /// Search the text shown again and reload the recent history, unless a new text waits.
    pub(crate) fn refresh_search(&self) {
        let mut work = lock(&self.search_work);
        if work.query.is_none() {
            work.refresh = true;
        }
        drop(work);
        self.search.notify_one();
    }

    fn take_search(&self) -> Option<NextSearch> {
        let mut work = lock(&self.search_work);
        if let Some(query) = work.query.take() {
            work.refresh = false;
            Some(NextSearch::Query(query))
        } else if work.refresh {
            work.refresh = false;
            Some(NextSearch::Refresh)
        } else {
            None
        }
    }
}

/// The data and the catalog state the views were computed for.
#[derive(Clone)]
struct Shown {
    data: u64,
    files: u64,
    track_stats: u64,
    catalog: CatalogState,
    availability: Option<std::sync::Arc<tape_catalog::ReportedAvailability>>,
}

/// Keeps the tags and the catalog views current.
pub(crate) async fn library(state: AppState) {
    let projections = state.projections();
    let mut computed: Option<tokio::time::Instant> = None;
    loop {
        projections.library.notified().await;
        // Files changing only: shown with what else comes until it is time.
        if let Some(computed) = computed {
            let due = computed + FILES_EVERY;
            while !projections.urgent.load(Ordering::Acquire) {
                tokio::select! {
                    biased;
                    () = tokio::time::sleep_until(due) => break,
                    () = projections.library.notified() => {}
                }
            }
        }
        let urgent = projections.urgent.swap(false, Ordering::AcqRel);
        let files = projections.files.load(Ordering::Acquire);
        if let Err(error) = compute_library(&state).await {
            state.publish_last_error(error);
        }
        // Files changing meanwhile dropped what was computed: an urgent
        // change is computed again at once.
        if urgent && projections.files.load(Ordering::Acquire) != files {
            projections.urgent.store(true, Ordering::Release);
        }
        computed = Some(tokio::time::Instant::now());
    }
}

/// Compute and publish the tags and the catalog views for the library's
/// data and the catalog state as they are now, unless they show them
/// already.
pub(crate) async fn compute_library(state: &AppState) -> AppResult<()> {
    let projections = state.projections();
    let shown = lock(&projections.shown).clone();
    let tags_shown = *lock(&projections.tags_shown);
    let data = projections.data.load(Ordering::Acquire);
    let files = projections.files.load(Ordering::Acquire);
    let shown = shown.filter(|shown| shown.data == data);
    let files_current = shown.as_ref().is_some_and(|shown| shown.files == files);
    let device = state.read_catalog_state(|v| v.availability_device);
    let target_changed = state
        .tags
        .read(|v| v.reported.as_ref().map(|(id, _)| *id) != device);
    let tags = (tags_shown != Some((data, files)) || target_changed).then(|| {
        let full = tags_shown.map(|(d, _)| d) != Some(data);
        let state = state.clone();
        tokio::spawn(async move {
            if full {
                tags::refresh(&state).await?;
            } else if tags_shown != Some((data, files)) {
                tags::refresh_files(&state).await?;
            }
            let reported = match device {
                Some(id) => Some((id, state.library.catalog.reported_tags(id).await?)),
                None => None,
            };
            state.tags.update(|v| v.reported = reported);
            Ok::<_, crate::AppError>(())
        })
    });
    let tags_current = tags_shown == Some((data, files));
    let result = compute_catalog(state, shown, data, files, files_current, tags_current).await;
    if let Some(tags) = tags {
        let tags_result = catalog::join_task(tags).await?;
        if tags_result.is_ok() {
            *lock(&projections.tags_shown) = Some((data, files));
        }
        result.and(tags_result)
    } else {
        result
    }
}

async fn compute_catalog(
    state: &AppState,
    shown: Option<Shown>,
    data: u64,
    files: u64,
    files_current: bool,
    tags_current: bool,
) -> AppResult<()> {
    let projections = state.projections();
    let wanted = state.read_catalog_state(Clone::clone);
    let track_stats = projections.track_stats.load(Ordering::Acquire);
    let track_stats_changed = (wanted.shows_home() || wanted.shows_tracks())
        && shown
            .as_ref()
            .is_some_and(|shown| shown.track_stats != track_stats);
    let top = |catalog: &CatalogState| catalog.navigation.top().map(|e| (e.id, e.route.clone()));
    let top_changed = !files_current
        || shown
            .as_ref()
            .is_none_or(|shown| top(&shown.catalog) != top(&wanted));
    if files_current
        && !track_stats_changed
        && !top_changed
        && shown.as_ref().is_some_and(|shown| shown.catalog == wanted)
    {
        return Ok(());
    }
    let marks = crate::files::downloads::download_marks(state);
    let mut resolved = wanted.clone();
    let (detail, error) = if top_changed {
        resolve_top(state, &marks, &mut resolved.navigation).await
    } else {
        (None, None)
    };
    if resolved.navigation != wanted.navigation {
        let settings = state.device.settings.current();
        resolved.follow_stack(true, |request| catalog::shown(&settings, request));
    }
    let catalog_changed = !files_current
        || track_stats_changed
        || shown.as_ref().is_none_or(|shown| {
            shown.catalog.version != resolved.version || shown.catalog.library != resolved.library
        });
    let device = resolved.availability_device;
    let previous = shown
        .as_ref()
        .filter(|_| files_current)
        .and_then(|v| v.availability.as_deref());
    let mut availability = None;
    let view = if catalog_changed {
        let known = (!track_stats_changed)
            .then_some(())
            .and_then(|()| shown.as_ref())
            .filter(|shown| catalog::same_listing(&shown.catalog, &resolved))
            .filter(|_| files_current || !resolved.library.local_only)
            .and_then(|_| {
                state.catalog.read(|view| {
                    view.listing().map(|_| catalog::Known {
                        view: view.clone(),
                        files_current,
                    })
                })
            });
        let known_summary = if tags_current
            && !resolved.library.local_only
            && let Some([tag_id]) = resolved.library.selected_tags()
        {
            Some(
                state
                    .tag_summaries
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .get(tag_id)
                    .copied()
                    .unwrap_or_default(),
            )
        } else {
            None
        };
        let mut view =
            catalog::catalog_view(&state.library, &resolved, &marks, known, known_summary).await?;
        if let Some(device) = device {
            let opened = detail.clone().unwrap_or_else(|| state.detail.current());
            availability =
                Some(fill_availability(state, device, &mut view, opened.as_ref(), previous).await?);
        }
        Some(view)
    } else if let Some(device) = device.filter(|_| top_changed) {
        let mut view = state.catalog.current();
        availability = Some(
            fill_availability(
                state,
                device,
                &mut view,
                detail.as_ref().and_then(Option::as_ref),
                previous,
            )
            .await?,
        );
        Some(view)
    } else {
        None
    };
    if projections.data.load(Ordering::Acquire) != data
        || projections.files.load(Ordering::Acquire) != files
        || ((resolved.shows_home() || resolved.shows_tracks())
            && projections.track_stats.load(Ordering::Acquire) != track_stats)
    {
        return Ok(());
    }
    // Not published if the state changed meanwhile: that change woke the
    // projection, which computes for it next.
    if let Some(catalog) = state.publish_catalog_for(wanted, resolved, view, detail) {
        if let Some(error) = error {
            state.publish_last_error(error);
        }
        *lock(&projections.shown) = Some(Shown {
            data,
            files,
            track_stats,
            catalog,
            availability: availability.or_else(|| {
                if device.is_some() {
                    shown.and_then(|v| v.availability)
                } else {
                    None
                }
            }),
        });
    }
    publish_rail(state, data, files).await
}

/// Only rows in the current window, rail, home shelves and open detail.
async fn fill_availability(
    state: &AppState,
    device: tape_core::ops::DeviceId,
    view: &mut crate::CatalogViewModel,
    detail: Option<&Detail>,
    previous: Option<&tape_catalog::ReportedAvailability>,
) -> AppResult<std::sync::Arc<tape_catalog::ReportedAvailability>> {
    use crate::{CatalogViewModel as View, PlayedItem};
    let mut blobs = Vec::new();
    let mut albums = Vec::new();
    let mut artists = Vec::new();
    let slot = match view {
        View::Home(h) => {
            albums.extend(
                h.added
                    .iter()
                    .chain(&h.forgotten)
                    .map(|a| a.album.id.clone()),
            );
            for p in &h.played {
                match &p.item {
                    PlayedItem::Album(a) => albums.push(a.id.clone()),
                    PlayedItem::Artist(a) => artists.push(a.id.clone()),
                    _ => {}
                }
            }
            &mut h.availability
        }
        View::Tracks(v) => {
            blobs.extend(
                v.window
                    .rows
                    .iter()
                    .chain(v.window.rail_rows.iter().map(|r| &r.row))
                    .filter_map(|r| r.blob),
            );
            &mut v.window.metadata.availability
        }
        View::Albums(v) => {
            albums.extend(
                v.window
                    .rows
                    .iter()
                    .chain(v.window.rail_rows.iter().map(|r| &r.row))
                    .map(|r| r.id.clone()),
            );
            &mut v.window.metadata.availability
        }
        View::Artists(v) => {
            artists.extend(
                v.window
                    .rows
                    .iter()
                    .chain(v.window.rail_rows.iter().map(|r| &r.row))
                    .map(|r| r.id.clone()),
            );
            &mut v.window.metadata.availability
        }
    };
    if let Some(d) = detail {
        match &d.item {
            DetailViewModel::Album(a) => {
                albums.push(a.id.clone());
                blobs.extend(a.tracks.iter().filter_map(|r| r.blob));
            }
            DetailViewModel::Artist(a) => {
                artists.push(a.id.clone());
                for album in &a.albums {
                    // The album menu queues the whole album, including other artists.
                    albums.push(album.id.clone());
                    blobs.extend(album.tracks.iter().filter_map(|r| r.blob));
                }
            }
        }
    }
    let reports = std::sync::Arc::new(
        state
            .library
            .catalog
            .reported_availability(device, &blobs, &albums, &artists, previous)
            .await?,
    );
    *slot = Some(reports.clone());
    Ok(reports)
}

/// The rail of the listing shown, once its first rows are published: a
/// listing comes up without waiting for it (ADR 0012). Tick labels are
/// published first so the rail renders right away; the sampled drag-preview
/// rows follow once loaded.
async fn publish_rail(state: &AppState, data: u64, files: u64) -> AppResult<()> {
    let Some(view) = state
        .catalog
        .read(|view| catalog::needs_rail(view).then(|| view.clone()))
    else {
        return Ok(());
    };
    let wanted = state.read_catalog_state(Clone::clone);
    let Some(mut plan) =
        catalog::load_rail_ticks(&state.library, &wanted, &view, state.rail_rows).await?
    else {
        return Ok(());
    };
    let projections = state.projections();
    if projections.data.load(Ordering::Acquire) != data
        || projections.files.load(Ordering::Acquire) != files
    {
        return Ok(());
    }
    let version = view.version();
    let request = view.listing().map(|shown| shown.request.clone());
    let mut ready_rows = plan.ready_rows.take();
    let has_ready_rows = ready_rows.is_some();
    let mut ticks_published = false;
    state.catalog.update(|current| {
        if current.version() == version
            && catalog::needs_rail(current)
            && current.listing().map(|shown| &shown.request) == request.as_ref()
        {
            catalog::apply_rail_ticks(current, plan.rail.clone());
            if let Some(rows) = ready_rows.take() {
                catalog::apply_rail_rows(current, rows);
            }
            ticks_published = true;
        }
    });
    if !ticks_published || has_ready_rows {
        return Ok(());
    }
    // Abort before loading sampled rows if another command already changed the listing.
    if state.read_catalog_state(|current| current.version) != wanted.version {
        return Ok(());
    }
    let marks = crate::files::downloads::download_marks(state);
    let Some(rows) = catalog::load_rail_rows(&state.library, &wanted, &marks, &view, plan).await?
    else {
        return Ok(());
    };
    if projections.data.load(Ordering::Acquire) != data
        || projections.files.load(Ordering::Acquire) != files
    {
        return Ok(());
    }
    if let Some(device) = wanted.availability_device {
        let mut next = state.catalog.current();
        if next.version() != version {
            return Ok(());
        }
        catalog::apply_rail_rows(&mut next, rows);
        let opened = state.detail.current();
        let reports = fill_availability(
            state,
            device,
            &mut next,
            opened.as_ref(),
            view.availability(),
        )
        .await?;
        if projections.data.load(Ordering::Acquire) == data
            && projections.files.load(Ordering::Acquire) == files
        {
            state.catalog.update(|v| {
                if v.version() == version {
                    *v = next
                }
            });
            if let Some(shown) = lock(&projections.shown).as_mut()
                && shown.catalog.version == version
            {
                shown.availability = Some(reports);
            }
        }
        return Ok(());
    }
    state.catalog.update(|current| {
        if current.version() == version
            && current.listing().map(|shown| &shown.request) == request.as_ref()
        {
            catalog::apply_rail_rows(current, rows);
        }
    });
    Ok(())
}

/// Resolve the top of the stack shown (ADR 0016): an entry whose subject is
/// gone is removed and the one under it is resolved in turn. The top found
/// takes its loaded route and name. Returns the detail to publish (`Some(None)`
/// clears it) and the error: an entry that fails to load stays as it is, with
/// no detail (its own, if it was shown, is kept).
async fn resolve_top(
    state: &AppState,
    marks: &DownloadMarks,
    navigation: &mut Navigation,
) -> (Option<Option<Detail>>, Option<crate::AppError>) {
    while let Some(entry) = navigation.top().cloned() {
        match load_top(state, marks, &entry).await {
            Ok(Some((route, name, item))) => {
                navigation.set_top(route, name);
                let detail = item.map(|item| Detail {
                    entry: entry.id,
                    item,
                });
                return (Some(detail), None);
            }
            Ok(None) => navigation.pop_top(),
            Err(error) => {
                // A refresh of the page shown keeps it; another page's
                // detail goes, since its entry is no longer on top.
                let shown = state.detail.read(|detail| detail.as_ref().map(|d| d.entry));
                let detail = (shown != Some(entry.id)).then_some(None);
                return (detail, Some(error));
            }
        }
    }
    (Some(None), None)
}

/// The entry's page loaded: its route (an album renamed), its name and, for
/// an album or artist, its detail. `None`: its subject is gone.
async fn load_top(
    state: &AppState,
    marks: &DownloadMarks,
    entry: &Entry,
) -> AppResult<Option<(Route, String, Option<DetailViewModel>)>> {
    let (route, item) = match &entry.route {
        Route::Album(id) => {
            let mut album = catalog::album_view(&state.library, marks, id).await?;
            let mut route = entry.route.clone();
            if album.tracks.is_empty()
                && let Some(destination) = replacement_album(state, entry.id, id).await?
            {
                album = catalog::album_view(&state.library, marks, &destination).await?;
                route = Route::Album(destination);
            }
            (route, DetailViewModel::Album(album))
        }
        Route::Artist(id) => {
            let artist = catalog::artist_view(&state.library, marks, id).await?;
            (entry.route.clone(), DetailViewModel::Artist(artist))
        }
        Route::Tag(id) => {
            let tag = state.library.catalog.tag(id).await?;
            return Ok(tag.map(|tag| (entry.route.clone(), tag.name, None)));
        }
        Route::Listing(_) => return Ok(Some((entry.route.clone(), entry.title.clone(), None))),
    };
    let has_tracks = item.tracks().next().is_some();
    Ok(has_tracks.then(|| (route, item.name().to_owned(), Some(item))))
}

/// Follow a vanished album only if every track last shown moved together.
async fn replacement_album(
    state: &AppState,
    entry: EntryId,
    id: &AlbumId,
) -> AppResult<Option<AlbumId>> {
    let ids: Vec<_> = state.detail.read(|detail| match detail {
        Some(Detail {
            entry: shown,
            item: DetailViewModel::Album(album),
        }) if *shown == entry && album.id == *id => {
            album.tracks.iter().map(|row| row.id.clone()).collect()
        }
        _ => Vec::new(),
    });
    let mut destination = None;
    for ids in ids.chunks(400) {
        let query = TrackQuery::new().filter(TrackFilter::Ids(ids.to_vec()));
        let tracks = state.library.catalog.tracks(query).await?;
        if tracks.len() != ids.len() {
            return Ok(None);
        }
        for track in tracks {
            if destination.get_or_insert_with(|| track.album_id.clone()) != &track.album_id {
                return Ok(None);
            }
        }
    }
    Ok(destination.filter(|destination| destination != id))
}

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|e| e.into_inner())
}

/// Answers the search palette, the latest text only.
pub(crate) async fn search(state: AppState) {
    loop {
        let Some(next) = state.projections().take_search() else {
            state.projections().search.notified().await;
            continue;
        };
        let result = match next {
            NextSearch::Query(text) => search::palette(&state, text).await,
            NextSearch::Refresh => search::refresh(&state).await,
        };
        if let Err(error) = result {
            state.publish_last_error(error);
        }
    }
}
