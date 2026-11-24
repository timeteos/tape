use std::collections::HashMap;
use std::ops::Range;

use crate::catalog::FIRST_ROWS;
use crate::{
    AlbumSortSpec, GroupBy, ListingPlace, Page, RequestType, TagSelection, TrackSortSpec,
    default_album_sort,
};

/// Source of truth for what the catalog should show. Each method is one
/// command (`AppCommand`); none can make a meaningless state.
///
/// View models (`CatalogViewModel`, `TagsViewModel::request`) are
/// derived from this state; controllers never reconstruct it from them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct CatalogState {
    /// What the library shows, and what a closed page returns to.
    pub(crate) library: Listing,
    /// An album or artist page opened over it.
    pub(crate) page: Option<Page>,
    /// An album or artist opened beside the listing.
    pub(crate) panel: Option<Page>,
    /// Last range asked for each view in this session, with its
    /// ordering epoch.
    ranges: HashMap<RequestType, (u64, Range<usize>)>,
    /// Window length last asked for; a listing seen for the first time (or
    /// after its order changed) starts at `0..window_len`.
    window_len: usize,
    /// Monotonic counter bumped whenever an ordering or `local_only` change
    /// invalidates remembered ranges.
    next_epoch: u64,
}

impl Default for CatalogState {
    fn default() -> Self {
        Self {
            library: Listing::default(),
            page: None,
            panel: None,
            ranges: HashMap::new(),
            window_len: FIRST_ROWS.len(),
            next_epoch: 1,
        }
    }
}

/// A listing of the library.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Listing {
    pub(crate) shown: Shown,
    /// Only what is on this device. Pages ignore it.
    pub(crate) local_only: bool,
    /// The rows of the listing the UI asks for.
    pub(crate) range: Range<usize>,
    /// Ordering epoch of this listing; bumps when sort or `local_only` resets
    /// its position.
    pub(crate) epoch: u64,
}

impl Default for Listing {
    fn default() -> Self {
        Self {
            shown: Shown::Albums {
                sort: default_album_sort(),
            },
            local_only: false,
            range: FIRST_ROWS,
            epoch: 0,
        }
    }
}

impl Listing {
    pub(crate) fn selected_tags(&self) -> Option<&[tape_core::TagId]> {
        match &self.shown {
            Shown::Tracks { selection, .. } => selection.as_ref().map(TagSelection::ids),
            _ => None,
        }
    }

    pub(crate) fn request(&self) -> crate::CatalogRequest {
        crate::CatalogRequest {
            request: self.shown.request(),
            local_only: self.local_only,
        }
    }

    pub(crate) fn place(&self) -> ListingPlace {
        ListingPlace {
            request: self.shown.request(),
            epoch: self.epoch,
        }
    }
}

/// What a listing lists, and in which order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Shown {
    Tracks {
        selection: Option<TagSelection>,
        sort: TrackSortSpec,
    },
    Albums {
        sort: AlbumSortSpec,
    },
    Artists,
}

impl Shown {
    pub(crate) fn request(&self) -> RequestType {
        match self {
            Shown::Tracks {
                selection: Some(selection),
                ..
            } => RequestType::TagView(selection.clone()),
            Shown::Tracks {
                selection: None, ..
            } => RequestType::FullLibrary(GroupBy::Track),
            Shown::Albums { .. } => RequestType::FullLibrary(GroupBy::Album),
            Shown::Artists => RequestType::FullLibrary(GroupBy::Artist),
        }
    }
}

impl CatalogState {
    pub(crate) fn show_in_panel(&mut self, page: Page) {
        self.page = None;
        self.panel = Some(page);
    }

    pub(crate) fn hide_panel(&mut self) {
        self.panel = None;
    }

    /// Show a new base listing and restore its last window.
    pub(crate) fn show(&mut self, shown: Shown, local_only: bool) {
        self.page = None;
        let view = shown.request();
        if self.library.local_only != local_only {
            self.library.local_only = local_only;
            self.ranges.clear();
            self.reset_current();
        } else if self.library.shown.request() != view {
            self.ranges.insert(
                self.library.shown.request(),
                (self.library.epoch, self.library.range.clone()),
            );
            if let Some((epoch, range)) = self.ranges.remove(&view) {
                self.library.epoch = epoch;
                self.library.range = range;
            } else {
                self.reset_current();
            }
        } else if self.library.shown != shown {
            self.reset_current();
        }
        self.library.shown = shown;
    }

    /// `OpenAlbum`, `OpenArtist`.
    pub(crate) fn open(&mut self, page: Page) {
        self.hide_panel();
        self.page = Some(page);
    }

    /// `ClosePage`: back to the listing under it.
    pub(crate) fn close_page(&mut self) {
        self.page = None;
    }

    /// `SetRange`: dropped unless `listing` is the one currently shown
    /// without a page open, so a late request from an earlier view or order
    /// never overwrites the current listing's window.
    pub(crate) fn set_range(&mut self, listing: &ListingPlace, range: Range<usize>) {
        if self.page.is_none() && self.library.place() == *listing {
            self.window_len = range.len().clamp(1, crate::MAX_ROWS);
            self.library.range = range;
        }
    }

    /// Apply a sort only while its base listing is still visible.
    pub(crate) fn sort(&mut self, shown: Shown) {
        if self.page.is_none() && self.library.shown.request() == shown.request() {
            self.show(shown, self.library.local_only);
        }
    }

    fn reset_current(&mut self) {
        self.library.epoch = self.next_epoch;
        self.next_epoch += 1;
        self.library.range = 0..self.window_len;
    }
}

#[cfg(test)]
mod tests;
