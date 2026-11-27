use std::collections::HashMap;
use std::ops::Range;

use crate::catalog::FIRST_ROWS;
use crate::{
    AlbumSortSpec, CatalogVersion, GroupBy, Page, RequestType, TagSelection, TrackSortSpec,
    default_album_sort,
};

/// The base catalog view and, for listings, its sort.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub(crate) enum Shown {
    Home,
    Tracks {
        selection: Option<TagSelection>,
        sort: TrackSortSpec,
    },
    Albums {
        sort: AlbumSortSpec,
    },
    Artists,
}

impl Default for Shown {
    fn default() -> Self {
        Self::Albums {
            sort: default_album_sort(),
        }
    }
}

impl Shown {
    pub(crate) fn request(&self) -> RequestType {
        match self {
            Self::Home => RequestType::Home,
            Self::Tracks {
                selection: Some(selection),
                ..
            } => RequestType::TagView(selection.clone()),
            Self::Tracks {
                selection: None, ..
            } => RequestType::FullLibrary(GroupBy::Track),
            Self::Albums { .. } => RequestType::FullLibrary(GroupBy::Album),
            Self::Artists => RequestType::FullLibrary(GroupBy::Artist),
        }
    }
}

/// Source of truth for what the catalog should show. Each method is one
/// command (`AppCommand`); none can make a meaningless state.
///
/// View models (`CatalogViewModel`, `TagsViewModel::request`) are
/// derived from this state; controllers never reconstruct it from them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct CatalogState {
    /// Monotonic token for the current catalog view.
    /// Bumped whenever the shown listing, filter, sort, or open page changes;
    /// unchanged by `set_range`, panel changes while no page is open, or data
    /// refreshes (ADR 0015).
    pub(crate) version: CatalogVersion,
    /// What the library shows, and what a closed page returns to.
    pub(crate) library: Listing,
    /// An album or artist page opened over it.
    pub(crate) page: Option<Page>,
    /// An album or artist opened beside the listing.
    pub(crate) panel: Option<Page>,
    /// Last window remembered when leaving each listing. Restored only when the
    /// view is reopened with the exact same `(shown, local_only)`.
    left: HashMap<RequestType, Listing>,
    /// Window length last asked for; a listing seen for the first time (or
    /// after its order or `local_only` changed) starts at `0..window_len`.
    window_len: usize,
}

impl Default for CatalogState {
    fn default() -> Self {
        Self {
            version: CatalogVersion::next(),
            library: Listing::default(),
            page: None,
            panel: None,
            left: HashMap::new(),
            window_len: FIRST_ROWS.len(),
        }
    }
}

/// The base catalog view and the options shared across listings.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Listing {
    pub(crate) shown: Shown,
    pub(crate) local_only: bool,
    /// The rows of the listing the UI asks for.
    pub(crate) range: Range<usize>,
}

impl Default for Listing {
    fn default() -> Self {
        Self {
            shown: Shown::default(),
            local_only: false,
            range: FIRST_ROWS,
        }
    }
}

impl Listing {
    pub(crate) fn request(&self) -> RequestType {
        self.shown.request()
    }

    pub(crate) fn selected_tags(&self) -> Option<&[tape_core::TagId]> {
        match &self.shown {
            Shown::Tracks {
                selection: Some(selection),
                ..
            } => Some(selection.ids()),
            Shown::Home
            | Shown::Tracks {
                selection: None, ..
            }
            | Shown::Albums { .. }
            | Shown::Artists => None,
        }
    }

    fn same_spec(&self, shown: &Shown, local_only: bool) -> bool {
        self.shown == *shown && self.local_only == local_only
    }
}

impl CatalogState {
    pub(crate) fn show_in_panel(&mut self, page: Page) {
        if self.page.take().is_some() {
            self.version = CatalogVersion::next();
        }
        self.panel = Some(page);
    }

    pub(crate) fn hide_panel(&mut self) {
        self.panel = None;
    }

    pub(crate) fn shows_home(&self) -> bool {
        self.page.is_none() && self.library.shown == Shown::Home
    }

    /// Show a base view, restoring a listing's last window when `(shown, local_only)`
    /// still matches.
    pub(crate) fn show(&mut self, shown: Shown, local_only: bool) {
        let closed_page = self.page.take().is_some();
        if self.library.same_spec(&shown, local_only) {
            if closed_page {
                self.version = CatalogVersion::next();
            }
            return;
        }
        self.version = CatalogVersion::next();
        let view = shown.request();
        let prev_view = self.library.request();
        if view != prev_view {
            let prev = std::mem::replace(
                &mut self.library,
                Listing {
                    shown: shown.clone(),
                    local_only,
                    range: 0..self.window_len,
                },
            );
            if prev_view != RequestType::Home {
                self.left.insert(prev_view, prev);
            }
            if let Some(remembered) = self.left.remove(&view)
                && remembered.same_spec(&shown, local_only)
            {
                self.library = remembered;
            }
        } else {
            // Same view with a different sort or local_only filter: restart at the top.
            self.library = Listing {
                shown,
                local_only,
                range: 0..self.window_len,
            };
        }
    }

    /// `OpenAlbum`, `OpenArtist`.
    pub(crate) fn open(&mut self, page: Page) {
        self.hide_panel();
        if self.page.as_ref() != Some(&page) {
            self.page = Some(page);
            self.version = CatalogVersion::next();
        }
    }

    /// `ClosePage`: back to the base catalog view.
    pub(crate) fn close_page(&mut self) {
        if self.page.take().is_some() {
            self.version = CatalogVersion::next();
        }
    }

    /// `SetRange`: dropped unless `version` matches the current catalog state
    /// with no page open, so a late request from an earlier view or order never
    /// overwrites the current listing's window.
    pub(crate) fn set_range(&mut self, version: CatalogVersion, range: Range<usize>) {
        if self.page.is_none() && self.library.shown != Shown::Home && self.version == version {
            self.window_len = range.len().clamp(1, crate::MAX_ROWS);
            self.library.range = range;
        }
    }
}

#[cfg(test)]
mod tests;
