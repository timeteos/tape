use std::collections::HashMap;
use std::ops::Range;

use tape_core::TagId;

use crate::catalog::FIRST_ROWS;
use crate::{
    AlbumSortSpec, ListingKind, ListingPlace, Page, TagSelection, TrackSortSpec, default_album_sort,
};

/// Source of truth for what the catalog should show. Each method is one
/// command (`AppCommand`); none can make a meaningless state.
///
/// View models (`CatalogViewModel`, `TagsViewModel::selected_tags`) are
/// derived from this state; controllers never reconstruct it from them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct CatalogState {
    /// What the library shows, and what a closed page returns to.
    pub(crate) library: Listing,
    /// An album or artist page opened over it.
    pub(crate) page: Option<Page>,
    /// An album or artist opened beside the listing.
    pub(crate) panel: Option<Page>,
    /// Last range asked for each `(tags, kind)` in this session, with its
    /// ordering epoch.
    ranges: HashMap<(TagSelection, ListingKind), (u64, Range<usize>)>,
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
    /// `None`: no tag filter. `Some(empty)`: tracks without tags.
    /// Kept sorted and de-duplicated.
    pub(crate) selected_tags: Option<Vec<TagId>>,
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
            selected_tags: None,
            local_only: false,
            range: FIRST_ROWS,
            epoch: 0,
        }
    }
}

impl Listing {
    pub(crate) fn key(&self) -> (TagSelection, ListingKind) {
        (
            TagSelection::from_sorted_tags(self.selected_tags.as_deref()),
            self.shown.kind(),
        )
    }

    pub(crate) fn place(&self) -> ListingPlace {
        let (tags, kind) = self.key();
        ListingPlace {
            tags,
            kind,
            epoch: self.epoch,
        }
    }
}

/// The selected tags, sorted and de-duplicated, as a listing keeps them.
pub(crate) fn sorted_tags(mut tags: Vec<TagId>) -> Vec<TagId> {
    tags.sort();
    tags.dedup();
    tags
}

/// What a listing lists, and in which order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Shown {
    Tracks { sort: TrackSortSpec },
    Albums { sort: AlbumSortSpec },
    Artists,
}

impl Shown {
    pub(crate) fn kind(&self) -> ListingKind {
        match self {
            Shown::Tracks { .. } => ListingKind::Tracks,
            Shown::Albums { .. } => ListingKind::Albums,
            Shown::Artists => ListingKind::Artists,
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

    /// `ShowTracks`, `ShowAlbums`, `ShowArtists`.
    pub(crate) fn show(&mut self, shown: Shown) {
        if self.page.is_none() && self.library.shown == shown {
            return;
        }
        self.remember_current();
        self.library.shown = shown;
        self.restore_or_start();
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
            self.library.range = range.clone();
            self.ranges
                .insert(self.library.key(), (self.library.epoch, range));
        }
    }

    /// `SetTagFilter`: the listing shows `shown`, the sort the new selection's
    /// view has.
    pub(crate) fn set_selected_tags(&mut self, tags: Option<Vec<TagId>>, shown: Shown) {
        let tags = tags.map(sorted_tags);
        if self.page.is_none() && self.library.selected_tags == tags && self.library.shown == shown
        {
            return;
        }
        self.remember_current();
        self.library.selected_tags = tags;
        self.library.shown = shown;
        self.restore_or_start();
    }

    /// `SetTrackSort`: dropped unless tracks are shown without a page. The
    /// rows restart at the first: the list shows its top in a new order.
    pub(crate) fn set_track_sort(&mut self, sort: TrackSortSpec) {
        if let (None, Shown::Tracks { sort: shown }) = (&self.page, &mut self.library.shown) {
            *shown = sort;
            self.reset_current();
        }
    }

    /// `SetAlbumSort`: dropped unless albums are shown without a page. The
    /// rows restart at the first.
    pub(crate) fn set_album_sort(&mut self, sort: AlbumSortSpec) {
        if let (None, Shown::Albums { sort: shown }) = (&self.page, &mut self.library.shown) {
            *shown = sort;
            self.reset_current();
        }
    }

    /// `SetLocalOnly`: changes membership of every listing, so all remembered
    /// ranges are dropped and the active listing restarts at the first row.
    pub(crate) fn set_local_only(&mut self, local_only: bool) {
        self.library.local_only = local_only;
        self.page = None;
        self.ranges.clear();
        self.library.epoch = self.alloc_epoch();
        self.library.range = 0..self.window_len;
    }

    fn alloc_epoch(&mut self) -> u64 {
        let epoch = self.next_epoch;
        self.next_epoch += 1;
        epoch
    }

    fn remember_current(&mut self) {
        self.ranges.insert(
            self.library.key(),
            (self.library.epoch, self.library.range.clone()),
        );
    }

    fn restore_or_start(&mut self) {
        self.page = None;
        if let Some((epoch, range)) = self.ranges.get(&self.library.key()).cloned() {
            self.library.epoch = epoch;
            self.library.range = range;
        } else {
            self.library.epoch = self.alloc_epoch();
            self.library.range = 0..self.window_len;
        }
    }

    fn reset_current(&mut self) {
        self.page = None;
        self.ranges.remove(&self.library.key());
        self.library.epoch = self.alloc_epoch();
        self.library.range = 0..self.window_len;
    }
}

#[cfg(test)]
mod tests;
