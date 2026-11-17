//! The scroll position of each view. The root owns it, not the view's
//! element: an element dies when a page replaces its listing, and the
//! position would die with it. It follows the view that arrives, never the
//! command sent.

use std::collections::HashMap;

use gpui::{Pixels, Point, ScrollHandle, UniformListScrollHandle};
use tape_app::{AlbumSortSpec, CatalogViewModel, TrackSortSpec};
use tape_core::{AlbumId, ArtistId, TagId};

#[derive(Default)]
pub(crate) struct ListingScroll {
    pub tracks: UniformListScrollHandle,
    pub albums: UniformListScrollHandle,
    pub artists: UniformListScrollHandle,
    /// The album or artist page open over a listing.
    pub page: ScrollHandle,
    shown: Option<View>,
    /// Where each view was when it was left, in the order it had.
    left: HashMap<Place, (Order, Point<Pixels>)>,
}

/// Which view: each keeps one position.
#[derive(Clone, PartialEq, Eq, Hash)]
enum Place {
    Tracks(Option<Vec<TagId>>),
    Albums(Option<Vec<TagId>>),
    Artists(Option<Vec<TagId>>),
    Album(AlbumId),
    Artist(ArtistId),
}

/// The order of its rows: a position means nothing under another.
#[derive(Clone, PartialEq, Eq)]
struct Order {
    sort: Sort,
    local_only: bool,
}

#[derive(Clone, PartialEq, Eq)]
enum Sort {
    Tracks(TrackSortSpec),
    Albums(AlbumSortSpec),
    /// Artists and pages.
    Fixed,
}

struct View {
    place: Place,
    order: Order,
}

impl View {
    fn of(view: &CatalogViewModel) -> Self {
        let (place, sort, local_only) = match view {
            CatalogViewModel::Tracks(v) => (
                Place::Tracks(v.filter.tags.clone()),
                Sort::Tracks(v.sort),
                v.filter.local_only,
            ),
            CatalogViewModel::Albums(v) => (
                Place::Albums(v.filter.tags.clone()),
                Sort::Albums(v.sort),
                v.filter.local_only,
            ),
            CatalogViewModel::Artists(v) => (
                Place::Artists(v.filter.tags.clone()),
                Sort::Fixed,
                v.filter.local_only,
            ),
            CatalogViewModel::Album(v) => (Place::Album(v.id.clone()), Sort::Fixed, false),
            CatalogViewModel::Artist(v) => (Place::Artist(v.id.clone()), Sort::Fixed, false),
        };
        Self {
            place,
            order: Order { sort, local_only },
        }
    }
}

impl ListingScroll {
    /// The catalog shows `view`. Another view than the one shown: the position
    /// of the one left is remembered, and the new one goes back to its own, or
    /// to its top when never seen or when its order changed since. The same
    /// view in another order goes to its top. The same view in the same order
    /// (new rows, a refresh) stays where it is. Whether the rows shown are
    /// other rows than before: the view or its order changed.
    pub(crate) fn show(&mut self, view: &CatalogViewModel) -> bool {
        let next = View::of(view);
        let changed = match self.shown.take() {
            Some(shown) if shown.place == next.place => {
                let reordered = shown.order != next.order;
                if reordered {
                    self.handle(&next.place).set_offset(Point::default());
                }
                reordered
            }
            shown => {
                if let Some(shown) = shown {
                    let offset = self.handle(&shown.place).offset();
                    self.left.insert(shown.place, (shown.order, offset));
                }
                let offset = match self.left.remove(&next.place) {
                    Some((order, offset)) if order == next.order => offset,
                    _ => Point::default(),
                };
                self.handle(&next.place).set_offset(offset);
                true
            }
        };
        self.shown = Some(next);
        changed
    }

    fn handle(&self, place: &Place) -> ScrollHandle {
        match place {
            Place::Tracks(_) => self.tracks.0.borrow().base_handle.clone(),
            Place::Albums(_) => self.albums.0.borrow().base_handle.clone(),
            Place::Artists(_) => self.artists.0.borrow().base_handle.clone(),
            Place::Album(_) | Place::Artist(_) => self.page.clone(),
        }
    }
}

#[cfg(test)]
mod tests;
