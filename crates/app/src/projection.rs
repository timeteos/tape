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

use tokio::sync::Notify;

use crate::AppResult;
use crate::catalog::{self, search, tags};
use crate::state::app::AppState;
use crate::state::catalog_state::CatalogState;

#[derive(Default)]
pub(crate) struct Projections {
    library: Notify,
    /// How many times the library's data changed.
    data: AtomicU64,
    /// What the tags and catalog views show; `None` until first computed.
    /// Only [`compute_library`] reads and writes it, one call at a time.
    shown: Mutex<Option<Shown>>,
    search: Notify,
    /// The text to search, until the search task takes it.
    wanted: Mutex<Option<String>>,
    check: Notify,
    /// The files the catalog view published last shows as here, until the
    /// check task takes them (`files::check`).
    to_check: Mutex<Option<Vec<(tape_core::BlobId, std::path::PathBuf)>>>,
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
    }

    /// The files the catalog view published last shows as here, once some
    /// are there to check.
    pub(crate) async fn files_to_check(
        &self,
    ) -> Option<Vec<(tape_core::BlobId, std::path::PathBuf)>> {
        self.check.notified().await;
        lock(&self.to_check).take()
    }

    /// Search this text; a text not searched yet is replaced.
    pub(crate) fn search(&self, text: String) {
        *self.wanted.lock().unwrap_or_else(|e| e.into_inner()) = Some(text);
        self.search.notify_one();
    }
}

/// The data and the catalog state the views were computed for.
#[derive(Clone)]
struct Shown {
    data: u64,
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
    if shown.as_ref().is_some_and(|shown| shown.catalog == wanted) {
        return Ok(());
    }
    // Paging or sorting the same listing does not change its totals, and
    // paging does not change its rail: they are not read again on each
    // scroll.
    let known = shown
        .filter(|shown| catalog::same_listing(&shown.catalog, &wanted))
        .and_then(|_| state.catalog.read(catalog::known_of));
    let failures = crate::files::downloads::failures(state);
    let view = catalog::catalog_view(&state.library, &wanted, &failures, known).await?;
    let shown_files = crate::files::check::shown_local_files(&view);
    // Not published if the state changed meanwhile: that change woke the
    // projection, which computes for it next.
    if state.publish_catalog_for(&wanted, view) {
        *lock(&projections.shown) = Some(Shown {
            data,
            catalog: wanted,
        });
        if !shown_files.is_empty() {
            *lock(&projections.to_check) = Some(shown_files);
            projections.check.notify_one();
        }
    }
    Ok(())
}

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|e| e.into_inner())
}

/// Answers the search palette, the latest text only.
pub(crate) async fn search(state: AppState) {
    loop {
        state.projections().search.notified().await;
        let wanted = (state.projections().wanted.lock())
            .unwrap_or_else(|e| e.into_inner())
            .take();
        let Some(text) = wanted else {
            continue;
        };
        if let Err(error) = search::palette(&state, text).await {
            state.publish_last_error(error);
        }
    }
}
