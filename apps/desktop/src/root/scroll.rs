//! The scroll position of each view. The root owns it, not the view's
//! element: an element dies when a page replaces its listing, and the
//! position would die with it. It follows the view that arrives, never the
//! command sent.
//!
//! Listings store a logical item anchor ([`ScrollAnchor`]) rather than raw
//! pixels, so horizontal window resizes, sidebar drags and density/text-size
//! changes keep the same item pinned without scrolling away.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use gpui::{Pixels, Point, ScrollHandle, Size, point, px};
use tape_app::{AlbumSortSpec, CatalogViewModel, GroupBy, RequestType, TrackSortSpec};

/// Logical position in a uniform list or grid: independent of column count,
/// card height, row density and text size.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum ScrollAnchor {
    /// Inside the top padding (`0` = very top of the view).
    Top(Pixels),
    /// Anchored to `index` (top-left item in a grid, top row in a list) and a
    /// `[0.0, 1.0)` share of one line's height scrolled past its top.
    Item { index: usize, line_fraction: f32 },
}

impl Default for ScrollAnchor {
    fn default() -> Self {
        Self::Top(px(0.))
    }
}

/// The layout geometry needed to convert between a [`ScrollAnchor`] and a
/// GPUI pixel scroll offset.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct ScrollGeometry {
    pub columns: usize,
    pub line_height: Pixels,
    pub top_padding: Pixels,
}

impl ScrollAnchor {
    pub(crate) fn item_index(self) -> usize {
        match self {
            Self::Top(_) => 0,
            Self::Item { index, .. } => index,
        }
    }

    /// Derive the anchor corresponding to GPUI `offset_y` (`<= 0`) under
    /// `geometry`.
    pub(crate) fn derive(offset_y: Pixels, geometry: ScrollGeometry) -> Self {
        let scroll_y = (-offset_y).max(px(0.));
        let stride = f32::from(geometry.line_height);
        if stride <= 0. || scroll_y <= px(0.) || scroll_y < geometry.top_padding {
            return Self::Top(scroll_y);
        }
        let pos = f32::from(scroll_y - geometry.top_padding);
        let mut line = (pos / stride).floor().max(0.) as usize;
        let mut line_fraction = (pos - line as f32 * stride) / stride;
        if line_fraction >= 1. {
            line += 1;
            line_fraction = 0.;
        } else if line_fraction < 0. {
            line_fraction = 0.;
        }
        Self::Item {
            index: line * geometry.columns.max(1),
            line_fraction,
        }
    }

    /// Project this anchor into a GPUI `offset_y` (`<= 0`) under `geometry`.
    pub(crate) fn project(self, geometry: ScrollGeometry) -> Pixels {
        match self {
            Self::Top(y) => -y.max(px(0.)),
            Self::Item {
                index,
                line_fraction,
            } => {
                let line = index / geometry.columns.max(1);
                -(geometry.top_padding
                    + geometry.line_height * (line as f32 + line_fraction.clamp(0., 1.)))
            }
        }
    }
}

#[derive(Default)]
struct AnchoredScrollState {
    base: ScrollHandle,
    anchor: ScrollAnchor,
    /// True after a view switch or rail jump, until the next prepaint projects
    /// `anchor` with the live frame's geometry.
    pending_restore: bool,
    /// Exact clamped `offset.y` written at the end of the last prepaint.
    last_written: Option<Pixels>,
    /// Minimum scrollable `offset.y` (`<= 0`) of the last prepaint, used to
    /// clamp raw GPUI wheel deltas before interpreting them as movement.
    last_min_offset: Option<Pixels>,
    /// Geometry of the last prepaint.
    last_geometry: Option<ScrollGeometry>,
    /// First visible item after clamping, read by the navigation rail.
    first_visible: usize,
}

impl AnchoredScrollState {
    fn clamp_external(&self, offset_y: Pixels) -> Pixels {
        match self.last_min_offset {
            Some(min_offset) => clamp_offset_y(offset_y, min_offset),
            None => offset_y.min(px(0.)),
        }
    }

    /// If a user wheel/trackpad scroll arrived since the last prepaint, return
    /// its clamped `offset.y`; otherwise `None`.
    fn unprepainted_user_scroll(&self, external_offset_y: Pixels) -> Option<Pixels> {
        if self.pending_restore {
            return None;
        }
        let written = self.last_written?;
        let clamped = self.clamp_external(external_offset_y);
        (f32::from(clamped - written).abs() > AnchoredScrollHandle::OFFSET_EPSILON)
            .then_some(clamped)
    }
}

fn clamp_offset_y(offset_y: Pixels, min_offset: Pixels) -> Pixels {
    offset_y.max(min_offset).min(px(0.))
}

/// Root-owned scroll state for one virtualized catalog listing (tracks,
/// albums, or artists).
#[derive(Clone, Default)]
pub(crate) struct AnchoredScrollHandle(Rc<RefCell<AnchoredScrollState>>);

impl AnchoredScrollHandle {
    const OFFSET_EPSILON: f32 = 0.01;

    pub(crate) fn base_handle(&self) -> ScrollHandle {
        self.0.borrow().base.clone()
    }

    pub(crate) fn base_offset_y(&self) -> Pixels {
        self.0.borrow().base.offset().y
    }

    /// Whether the viewport is visually at the top (based on the last painted
    /// clamped scroll offset), even if a resize kept a non-top logical anchor.
    pub(crate) fn is_at_top(&self) -> bool {
        let st = self.0.borrow();
        st.last_written
            .is_none_or(|y| y >= -px(Self::OFFSET_EPSILON))
    }

    /// First visible item on screen, reflecting any un-prepainted wheel event
    /// so the rail highlight stays in sync on the same frame.
    pub(crate) fn first_visible(&self) -> usize {
        let st = self.0.borrow();
        if let Some(clamped_y) = st.unprepainted_user_scroll(st.base.offset().y)
            && let Some(geometry) = st.last_geometry
        {
            ScrollAnchor::derive(clamped_y, geometry).item_index()
        } else {
            st.first_visible
        }
    }

    /// The current logical anchor, incorporating any un-prepainted user scroll
    /// event if one arrived since the last frame.
    pub(crate) fn current_anchor(&self) -> ScrollAnchor {
        let st = self.0.borrow();
        if let Some(clamped_y) = st.unprepainted_user_scroll(st.base.offset().y)
            && let Some(geometry) = st.last_geometry
        {
            ScrollAnchor::derive(clamped_y, geometry)
        } else {
            st.anchor
        }
    }

    /// Restore a saved anchor or jump to a rail target. Projects immediately
    /// if a previous geometry is known, and marks `pending_restore` so the
    /// next prepaint re-projects with the live frame's geometry.
    pub(crate) fn jump_to(&self, anchor: ScrollAnchor) {
        let mut st = self.0.borrow_mut();
        st.anchor = anchor;
        st.pending_restore = true;
        let (offset_y, first_visible) = match st.last_geometry {
            Some(geometry) => {
                let clamped = st.clamp_external(anchor.project(geometry));
                (
                    clamped,
                    ScrollAnchor::derive(clamped, geometry).item_index(),
                )
            }
            None => {
                let offset_y = match anchor {
                    ScrollAnchor::Top(y) => -y.max(px(0.)),
                    ScrollAnchor::Item { .. } => px(0.),
                };
                (offset_y, anchor.item_index())
            }
        };
        st.first_visible = first_visible;
        st.base.set_offset(point(px(0.), offset_y));
        st.last_written = Some(offset_y);
    }

    /// Synchronize the GPUI scroll offset and logical anchor during `prepaint`.
    ///
    /// `external_offset_y` must be read from [`Self::base_offset_y`] *before*
    /// `Interactivity::prepaint` clamps the handle for the new frame's bounds,
    /// so external wheel/trackpad scrolling is distinguished from GPUI's
    /// automatic resize clamping.
    pub(crate) fn sync(
        &self,
        external_offset_y: Pixels,
        geometry: ScrollGeometry,
        item_count: usize,
        viewport: Size<Pixels>,
        contents: Size<Pixels>,
    ) -> Pixels {
        let mut st = self.0.borrow_mut();
        if item_count == 0 || geometry.line_height <= px(0.) {
            st.pending_restore = false;
            st.last_geometry = Some(geometry);
            st.last_min_offset = Some(px(0.));
            st.last_written = Some(px(0.));
            st.first_visible = 0;
            st.base.set_offset(Point::default());
            return px(0.);
        }

        let user_scroll = st.unprepainted_user_scroll(external_offset_y);
        if let Some(clamped_y) = user_scroll {
            let derive_geometry = st.last_geometry.unwrap_or(geometry);
            st.anchor = ScrollAnchor::derive(clamped_y, derive_geometry);
        }

        let geometry_changed = st.last_geometry != Some(geometry);
        let min_offset = (viewport.height - contents.height).min(px(0.));
        let raw_offset_y = match user_scroll {
            Some(clamped_y) if !geometry_changed => clamped_y,
            _ => st.anchor.project(geometry),
        };
        let offset_y = clamp_offset_y(raw_offset_y, min_offset);

        // Rebase only if a confirmed data shrink removed the anchored item.
        if let ScrollAnchor::Item { index, .. } = st.anchor
            && index >= item_count
        {
            st.anchor = ScrollAnchor::derive(offset_y, geometry);
        }

        let first_visible = ScrollAnchor::derive(offset_y, geometry).item_index();
        st.pending_restore = false;
        st.last_geometry = Some(geometry);
        st.last_min_offset = Some(min_offset);
        st.last_written = Some(offset_y);
        st.first_visible = first_visible;
        st.base.set_offset(point(px(0.), offset_y));
        offset_y
    }
}

#[derive(Default)]
pub(crate) struct ListingScroll {
    pub tracks: AnchoredScrollHandle,
    pub albums: AnchoredScrollHandle,
    pub artists: AnchoredScrollHandle,
    /// The home page: it keeps its place while a detail is open beside it.
    pub home: ScrollHandle,
    /// The home page's sideways shelves, which Shift and the wheel scroll.
    pub home_shelves: HomeShelves,
    shown: Option<Shown>,
    /// Where each listing was when it was left, with the structural key it had.
    left: HashMap<RequestType, (ScrollKey, ScrollAnchor)>,
}

#[derive(Default)]
pub(crate) struct HomeShelves {
    pub played: ScrollHandle,
    pub tags: ScrollHandle,
    pub added: ScrollHandle,
    pub forgotten: ScrollHandle,
}

#[derive(Clone, PartialEq, Eq)]
enum ScrollKey {
    Tracks {
        request: RequestType,
        sort: TrackSortSpec,
        local_only: bool,
    },
    Albums {
        sort: AlbumSortSpec,
        local_only: bool,
    },
    Artists {
        local_only: bool,
    },
}

impl ScrollKey {
    fn request(&self) -> RequestType {
        match self {
            Self::Tracks { request, .. } => request.clone(),
            Self::Albums { .. } => RequestType::FullLibrary(GroupBy::Album),
            Self::Artists { .. } => RequestType::FullLibrary(GroupBy::Artist),
        }
    }

    fn group_by(&self) -> GroupBy {
        match self {
            Self::Tracks { .. } => GroupBy::Track,
            Self::Albums { .. } => GroupBy::Album,
            Self::Artists { .. } => GroupBy::Artist,
        }
    }
}

#[derive(Clone, PartialEq, Eq)]
enum Shown {
    Home,
    Listing(ScrollKey),
}

impl Shown {
    fn of(view: &CatalogViewModel) -> Self {
        match view {
            CatalogViewModel::Home(_) => Self::Home,
            CatalogViewModel::Tracks(v) => Self::Listing(ScrollKey::Tracks {
                request: v.window.metadata.request.clone(),
                sort: v.sort,
                local_only: v.window.metadata.local_only,
            }),
            CatalogViewModel::Albums(v) => Self::Listing(ScrollKey::Albums {
                sort: v.sort,
                local_only: v.window.metadata.local_only,
            }),
            CatalogViewModel::Artists(v) => Self::Listing(ScrollKey::Artists {
                local_only: v.window.metadata.local_only,
            }),
        }
    }
}

impl ListingScroll {
    /// The catalog shows `view`. Another view than the one shown: the anchor of
    /// the listing left is remembered, and the new one goes back to its own if
    /// its structural scroll key still matches, or to the top otherwise.
    /// Returns whether the rows shown changed (another view, sort, or filter).
    pub(crate) fn show(&mut self, view: &CatalogViewModel) -> bool {
        let next = Shown::of(view);
        if self.shown.as_ref() == Some(&next) {
            return false;
        }
        if let Some(Shown::Listing(prev)) = self.shown.take() {
            let view_req = prev.request();
            let anchor = self.listing_handle(prev.group_by()).current_anchor();
            self.left.insert(view_req, (prev, anchor));
        }
        match &next {
            Shown::Listing(key) => {
                let view_req = key.request();
                let anchor = match self.left.remove(&view_req) {
                    Some((saved_key, anchor)) if saved_key == *key => anchor,
                    _ => ScrollAnchor::default(),
                };
                self.listing_handle(key.group_by()).jump_to(anchor);
            }
            Shown::Home => {}
        }
        self.shown = Some(next);
        true
    }

    fn listing_handle(&self, group: GroupBy) -> &AnchoredScrollHandle {
        match group {
            GroupBy::Track => &self.tracks,
            GroupBy::Album => &self.albums,
            GroupBy::Artist => &self.artists,
        }
    }
}

#[cfg(test)]
mod tests;
