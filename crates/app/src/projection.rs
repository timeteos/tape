//! The catalog, tags and search views are projections: each is computed from
//! what the library holds and from what the UI asked to see, by a task of
//! the session, never by the command that changed one of them.
//!
//! A command changes the state (`CatalogState`, the text searched) or the
//! library's data, says so here, and returns: the controller is free for the
//! next command while the queries run. A task computes for the latest
//! request only, and a change made while it computes makes it compute
//! again, so the view published last is never older than the last change.

use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};

use tape_core::{AlbumId, TrackFilter, TrackQuery};
use tokio::sync::Notify;

use crate::catalog::{self, search, tags};
use crate::files::downloads::DownloadMarks;
use crate::state::app::AppState;
use crate::state::catalog_state::CatalogState;
use crate::{AppResult, CatalogVersion, Page, PanelViewModel};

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

#[derive(Clone, Copy, PartialEq, Eq)]
struct RailKey {
    version: CatalogVersion,
    data: u64,
    local_only_files: Option<u64>,
}

struct AbortOnDrop<T>(tokio::task::JoinHandle<T>);

impl<T> Drop for AbortOnDrop<T> {
    fn drop(&mut self) {
        self.0.abort();
    }
}

struct ActiveRail {
    key: RailKey,
    handle: tokio::task::JoinHandle<()>,
}

impl Drop for ActiveRail {
    fn drop(&mut self) {
        self.handle.abort();
    }
}

#[derive(Default)]
pub(crate) struct Projections {
    library: Notify,
    /// Advances on play records while Home is shown.
    plays: AtomicU64,
    /// How many times the library's data changed.
    data: AtomicU64,
    files: AtomicU64,
    /// What the catalog and panel views show.
    /// Only [`compute_library`] reads and writes it, one call at a time.
    shown: Mutex<Option<Shown>>,
    /// Data and file revisions for which the tag list succeeded.
    tags_shown: Mutex<Option<(u64, u64)>>,
    /// The single background rail task currently computing for a listing.
    active_rail: Mutex<Option<ActiveRail>>,
    search: Notify,
    search_work: Mutex<SearchWork>,
}

impl Projections {
    /// What the catalog should show changed (`CatalogState`).
    pub(crate) fn query_changed(&self) {
        self.library.notify_one();
    }

    /// The library's tracks or tags changed.
    pub(crate) fn data_changed(&self) {
        self.data.fetch_add(1, Ordering::Release);
        self.library.notify_one();
        self.refresh_search();
    }

    pub(crate) fn files_changed(&self) {
        self.files.fetch_add(1, Ordering::Release);
        self.library.notify_one();
        self.refresh_search();
    }

    pub(crate) fn plays_changed(&self) {
        self.plays.fetch_add(1, Ordering::Release);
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
    plays: u64,
    catalog: CatalogState,
}

/// Keeps the tags and the catalog views current.
pub(crate) async fn library(state: AppState) {
    loop {
        state.projections().library.notified().await;
        if let Err(error) = compute_library(&state).await {
            state.publish_last_error(error);
        }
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
    let tags = (tags_shown != Some((data, files))).then(|| {
        let full = tags_shown.map(|(d, _)| d) != Some(data);
        let state = state.clone();
        tokio::spawn(async move {
            if full {
                tags::refresh(&state).await
            } else {
                tags::refresh_files(&state).await
            }
        })
    });
    let result = compute_catalog(state, shown, data, files, files_current).await;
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
) -> AppResult<()> {
    let projections = state.projections();
    if shown.is_none() && state.catalog_state.read(|catalog| catalog.page.is_some()) {
        catalog::close_gone_page(state).await?;
    }
    let wanted = state.catalog_state.current();
    let plays = projections.plays.load(Ordering::Acquire);
    let home_changed =
        wanted.shows_home() && shown.as_ref().is_some_and(|shown| shown.plays != plays);
    let panel_request = wanted.panel.as_ref().filter(|page| {
        shown
            .as_ref()
            .and_then(|shown| shown.catalog.panel.as_ref())
            != Some(*page)
            || !files_current
            // An explicit close can clear the view before the projection
            // sees the command, followed by a request for the same panel.
            || state.panel.read(Option::is_none)
    });
    if files_current
        && !home_changed
        && panel_request.is_none()
        && shown.as_ref().is_some_and(|shown| shown.catalog == wanted)
    {
        return Ok(());
    }
    let catalog_changed = !files_current
        || home_changed
        || shown.as_ref().is_none_or(|shown| {
            shown.catalog.version != wanted.version
                || shown.catalog.page != wanted.page
                || shown.catalog.library != wanted.library
        });
    let marks = if (catalog_changed && !wanted.shows_home()) || panel_request.is_some() {
        crate::files::downloads::download_marks(state)
    } else {
        Default::default()
    };
    let rail_key = RailKey {
        version: wanted.version,
        data,
        local_only_files: wanted.library.local_only.then_some(files),
    };
    let rail_in_flight = lock(&projections.active_rail)
        .as_ref()
        .is_some_and(|active| active.key == rail_key && !active.handle.is_finished());
    let (view, rail) = if catalog_changed {
        let known = shown
            .as_ref()
            .filter(|shown| catalog::same_listing(&shown.catalog, &wanted))
            .filter(|_| files_current || !wanted.library.local_only)
            .and_then(|_| {
                state.catalog.read(|view| {
                    view.listing().map(|_| catalog::Known {
                        view: view.clone(),
                        files_current,
                        rail_in_flight,
                    })
                })
            });
        let (view, rail) = catalog::catalog_view(&state.library, &wanted, &marks, known).await?;
        (Some(view), rail)
    } else {
        (None, None)
    };
    let (panel, panel_error) = match panel_request {
        Some(page) => match panel_view(state, &marks, page).await {
            Ok(item) => (Some(item), None),
            Err(error) => (Some(None), Some(error)),
        },
        None => (None, None),
    };
    if projections.data.load(Ordering::Acquire) != data
        || projections.files.load(Ordering::Acquire) != files
        || (wanted.shows_home() && projections.plays.load(Ordering::Acquire) != plays)
    {
        if let Some(rail) = rail {
            rail.abort();
        }
        return Ok(());
    }
    // Not published if the state changed meanwhile: that change woke the
    // projection, which computes for it next.
    if let Some(catalog) = state.publish_catalog_for(wanted, view, panel) {
        if let Some(error) = panel_error {
            state.publish_last_error(error);
        }
        *lock(&projections.shown) = Some(Shown {
            data,
            files,
            plays,
            catalog: catalog.clone(),
        });
        if let Some(rail) = rail {
            let task = state.clone();
            let rail = AbortOnDrop(rail);
            let handle = tokio::spawn(async move {
                let mut rail = rail;
                let joined = (&mut rail.0).await;
                let outcome = joined
                    .map_err(|error| crate::AppError::Failed(error.to_string()))
                    .and_then(|res| Ok(res?));
                match outcome {
                    Ok(rail) => task.publish_rail_for(&catalog, rail, || {
                        task.projections().data.load(Ordering::Acquire) == data
                            && (!catalog.library.local_only
                                || task.projections().files.load(Ordering::Acquire) == files)
                    }),
                    Err(error) => task.publish_last_error(error),
                }
            });
            *lock(&projections.active_rail) = Some(ActiveRail {
                key: rail_key,
                handle,
            });
        } else if !rail_in_flight && catalog_changed {
            *lock(&projections.active_rail) = None;
        }
    } else if let Some(rail) = rail {
        rail.abort();
    }
    Ok(())
}

async fn panel_view(
    state: &AppState,
    marks: &DownloadMarks,
    page: &Page,
) -> AppResult<Option<PanelViewModel>> {
    let item = match page {
        Page::Album(id) => {
            let mut album = catalog::album_view(&state.library, marks, id).await?;
            if album.tracks.is_empty()
                && let Some(destination) = replacement_album(state, id).await?
            {
                album = catalog::album_view(&state.library, marks, &destination).await?;
            }
            PanelViewModel::Album(album)
        }
        Page::Artist(id) => {
            PanelViewModel::Artist(catalog::artist_view(&state.library, marks, id).await?)
        }
    };
    let has_tracks = item.tracks().next().is_some();
    Ok(has_tracks.then_some(item))
}

/// Follow a vanished album only if every track last shown moved together.
async fn replacement_album(state: &AppState, id: &AlbumId) -> AppResult<Option<AlbumId>> {
    let ids: Vec<_> = state.panel.read(|panel| match panel {
        Some(PanelViewModel::Album(album)) if album.id == *id => {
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
