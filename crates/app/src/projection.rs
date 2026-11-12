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

use crate::controllers::app::{catalog, search, tags};
use crate::modes::app::AppState;
use crate::modes::catalog_state::CatalogState;

#[derive(Default)]
pub(crate) struct Projections {
    library: Notify,
    /// How many times the library's data changed.
    data: AtomicU64,
    search: Notify,
    /// The text to search, until the search task takes it.
    wanted: Mutex<Option<String>>,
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

    /// Search this text; a text not searched yet is replaced.
    pub(crate) fn search(&self, text: String) {
        *self.wanted.lock().unwrap_or_else(|e| e.into_inner()) = Some(text);
        self.search.notify_one();
    }
}

/// Keeps the tags and the catalog views current. `shown` is the state the
/// catalog view was last computed for: the one the library opened with.
pub(crate) async fn library(state: AppState, mut shown: CatalogState) {
    let mut seen = 0;
    loop {
        state.projections().library.notified().await;
        let data = state.projections().data.load(Ordering::Acquire);
        let data_changed = data != seen;
        if data_changed {
            // First: it drops from the catalog state the tags that are gone.
            if let Err(error) = tags::refresh(&state).await {
                state.publish_last_error(error);
                continue;
            }
        }
        let wanted = state.catalog_state.current();
        if !data_changed && wanted == shown {
            continue;
        }
        // Paging or sorting the same listing does not change its totals:
        // they are not read again on each scroll.
        let known_totals = (!data_changed && catalog::same_listing(&shown, &wanted))
            .then(|| state.catalog.read(catalog::listing_totals_of))
            .flatten();
        let failures = crate::downloads::failures(&state);
        match catalog::catalog_view(&state.library, &wanted, &failures, known_totals).await {
            // Not published if the state changed meanwhile: that change woke
            // this task, which computes for it next.
            Ok(view) => {
                if state.publish_catalog_for(&wanted, view) {
                    shown = wanted;
                    seen = data;
                }
            }
            Err(error) => state.publish_last_error(error),
        }
    }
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
