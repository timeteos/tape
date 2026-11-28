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
use crate::{AppResult, Page, PanelViewModel};

struct SearchWork {
    /// A new search query to run, until the search task takes it.
    query: Option<String>,
    /// Refresh only the recent search history (without re-running FTS).
    refresh_history: bool,
}

impl Default for SearchWork {
    fn default() -> Self {
        Self {
            query: None,
            // Load initial search history when the session starts.
            refresh_history: true,
        }
    }
}

enum NextSearch {
    Query(String),
    History,
}

#[derive(Default)]
pub(crate) struct Projections {
    library: Notify,
    /// Advances on play records while Home is shown.
    plays: AtomicU64,
    /// How many times the library's data changed.
    data: AtomicU64,
    /// What the tags, catalog and panel views show.
    /// Only [`compute_library`] reads and writes it, one call at a time.
    shown: Mutex<Option<Shown>>,
    search: Notify,
    search_work: Mutex<SearchWork>,
}

impl Projections {
    /// What the catalog should show changed (`CatalogState`).
    pub(crate) fn query_changed(&self) {
        self.library.notify_one();
    }

    /// The library's data changed: tracks, tags, or the files on this device.
    pub(crate) fn data_changed(&self) {
        self.data.fetch_add(1, Ordering::Release);
        self.library.notify_one();
        self.refresh_search_history();
    }

    pub(crate) fn plays_changed(&self) {
        self.plays.fetch_add(1, Ordering::Release);
        self.library.notify_one();
    }

    /// Search this text; a text not searched yet is replaced.
    pub(crate) fn search(&self, text: String) {
        let mut work = lock(&self.search_work);
        work.query = Some(text);
        work.refresh_history = false;
        drop(work);
        self.search.notify_one();
    }

    /// Reload recent search history without re-running FTS for a previous query.
    pub(crate) fn refresh_search_history(&self) {
        let mut work = lock(&self.search_work);
        if work.query.is_none() {
            work.refresh_history = true;
        }
        drop(work);
        self.search.notify_one();
    }

    fn take_search(&self) -> Option<NextSearch> {
        let mut work = lock(&self.search_work);
        if let Some(query) = work.query.take() {
            work.refresh_history = false;
            Some(NextSearch::Query(query))
        } else if work.refresh_history {
            work.refresh_history = false;
            Some(NextSearch::History)
        } else {
            None
        }
    }
}

/// The data and the catalog state the views were computed for.
#[derive(Clone)]
struct Shown {
    data: u64,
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
    let data = projections.data.load(Ordering::Acquire);
    // The views shown, if computed for the same data.
    let shown = shown.filter(|shown| shown.data == data);
    if shown.is_none() {
        // First: it drops from the catalog state the tags and the page
        // that are gone.
        tags::refresh(state).await?;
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
            // An explicit close can clear the view before the projection
            // sees the command, followed by a request for the same panel.
            || state.panel.read(Option::is_none)
    });
    if !home_changed
        && panel_request.is_none()
        && shown.as_ref().is_some_and(|shown| shown.catalog == wanted)
    {
        return Ok(());
    }
    let catalog_changed = home_changed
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
    let view = if catalog_changed {
        // Paging or sorting the same listing keeps its totals, and
        // paging keeps its rail.
        let known = shown
            .as_ref()
            .filter(|shown| catalog::same_listing(&shown.catalog, &wanted))
            .and_then(|_| state.catalog.read(catalog::known_of));
        Some(catalog::catalog_view(&state.library, &wanted, &marks, known).await?)
    } else {
        None
    };
    let (panel, panel_error) = match panel_request {
        Some(page) => match panel_view(state, &marks, page).await {
            Ok(item) => (Some(item), None),
            Err(error) => (Some(None), Some(error)),
        },
        None => (None, None),
    };
    if projections.data.load(Ordering::Acquire) != data
        || (wanted.shows_home() && projections.plays.load(Ordering::Acquire) != plays)
    {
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
            plays,
            catalog,
        });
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
            NextSearch::History => search::refresh_history(&state).await,
        };
        if let Err(error) = result {
            state.publish_last_error(error);
        }
    }
}
