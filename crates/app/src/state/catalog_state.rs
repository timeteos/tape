use std::ops::Range;

use tape_core::{AlbumId, ArtistId, TagId};

use crate::catalog::FIRST_ROWS;
use crate::{AlbumSortSpec, TrackSortSpec, default_album_sort};

/// Source of truth for what the catalog should show. Each method is one
/// command (`AppCommand`); none can make a meaningless state.
///
/// View models (`CatalogViewModel`, `TagsViewModel::selected_tags`) are
/// derived from this state; controllers never reconstruct it from them.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct CatalogState {
    /// What the library shows, and what a closed page returns to.
    pub(crate) library: Listing,
    /// An album or artist page opened over it.
    pub(crate) page: Option<Page>,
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
        }
    }
}

/// The selected tags, sorted and de-duplicated, as a listing keeps them.
pub(crate) fn sorted_tags(mut tags: Vec<TagId>) -> Vec<TagId> {
    tags.sort();
    tags.dedup();
    tags
}

/// What the device database remembers a view by: the tag selection, empty
/// for none, `:` for the tracks without tags. The local filter is not part
/// of it.
pub(crate) fn selection_key(selected_tags: &Option<Vec<TagId>>) -> String {
    match selected_tags {
        None => String::new(),
        Some(tags) => {
            let ids: Vec<&str> = tags.iter().map(|tag| tag.0.as_str()).collect();
            format!(":{}", ids.join(","))
        }
    }
}

/// What a listing lists, and in which order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Shown {
    Tracks { sort: TrackSortSpec },
    Albums { sort: AlbumSortSpec },
    Artists,
}

/// Which listing is shown, without its sort and range: what a tag selection
/// remembers it last showed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ListingKind {
    Tracks,
    Albums,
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

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Page {
    Album(AlbumId),
    Artist(ArtistId),
}

impl CatalogState {
    /// `ShowTracks`, `ShowAlbums`, `ShowArtists`.
    pub(crate) fn show(&mut self, shown: Shown) {
        self.library.shown = shown;
        self.show_listing_from_start();
    }

    /// `OpenAlbum`, `OpenArtist`.
    pub(crate) fn open(&mut self, page: Page) {
        self.page = Some(page);
    }

    /// `ClosePage`: back to the listing under it.
    pub(crate) fn close_page(&mut self) {
        self.page = None;
    }

    /// `SetRange`: dropped while a page is open, as it comes from a screen
    /// that is gone.
    pub(crate) fn set_range(&mut self, range: Range<usize>) {
        if self.page.is_none() {
            self.library.range = range;
        }
    }

    /// `SetTagFilter`: the listing shows `shown`, the sort the new selection's
    /// view has.
    pub(crate) fn set_selected_tags(&mut self, tags: Option<Vec<TagId>>, shown: Shown) {
        self.library.selected_tags = tags.map(sorted_tags);
        self.library.shown = shown;
        self.show_listing_from_start();
    }

    /// `SetTrackSort`: dropped unless tracks are shown without a page. The
    /// rows restart at the first: the list shows its top in a new order.
    pub(crate) fn set_track_sort(&mut self, sort: TrackSortSpec) {
        if let (None, Shown::Tracks { sort: shown }) = (&self.page, &mut self.library.shown) {
            *shown = sort;
            self.show_listing_from_start();
        }
    }

    /// `SetAlbumSort`: dropped unless albums are shown without a page. The
    /// rows restart at the first.
    pub(crate) fn set_album_sort(&mut self, sort: AlbumSortSpec) {
        if let (None, Shown::Albums { sort: shown }) = (&self.page, &mut self.library.shown) {
            *shown = sort;
            self.show_listing_from_start();
        }
    }

    /// `SetLocalOnly`.
    pub(crate) fn set_local_only(&mut self, local_only: bool) {
        self.library.local_only = local_only;
        self.show_listing_from_start();
    }

    /// The listing, as many rows as were asked for last, from the first.
    fn show_listing_from_start(&mut self) {
        self.page = None;
        self.library.range = 0..self.library.range.len();
    }
}

#[cfg(test)]
mod tests;
