use std::collections::HashMap;
use std::ops::Range;

use crate::catalog::FIRST_ROWS;
use crate::{
    AlbumSortSpec, CatalogVersion, GroupBy, Navigation, RequestType, TagSelection, TrackSortSpec,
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
    /// Session-wide selection, independent of remembered listing windows.
    pub(crate) availability_device: Option<tape_core::ops::DeviceId>,
    /// Monotonic token for the current catalog view.
    /// Bumped whenever the shown listing, filter or sort changes; unchanged
    /// by `set_range`, by the stacks (unless the listing follows them) or by
    /// data refreshes (ADR 0015).
    pub(crate) version: CatalogVersion,
    /// What the library lists.
    pub(crate) library: Listing,
    /// The pages opened over the screens (ADR 0016).
    pub(crate) navigation: Navigation,
    /// Last window remembered when leaving each listing. Restored only when the
    /// view is reopened with the exact same `(shown, local_only)`.
    left: HashMap<RequestType, Listing>,
    /// Initial window length for a listing seen for the first time (or after
    /// its order or `local_only` changed): starts at `0..window_len`.
    window_len: usize,
}

impl Default for CatalogState {
    fn default() -> Self {
        Self::with_window_len(FIRST_ROWS.len())
    }
}

impl CatalogState {
    /// A new catalog state whose listings start with `window_len` rows
    /// (clamped to `1..=MAX_ROWS`) until the UI asks for another range.
    pub(crate) fn with_window_len(window_len: usize) -> Self {
        let window_len = window_len.clamp(1, crate::MAX_ROWS);
        Self {
            availability_device: None,
            version: CatalogVersion::next(),
            library: Listing {
                range: 0..window_len,
                ..Listing::default()
            },
            navigation: Navigation::default(),
            left: HashMap::new(),
            window_len,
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
    pub(crate) fn shows_home(&self) -> bool {
        self.library.shown == Shown::Home
    }

    pub(crate) fn shows_tracks(&self) -> bool {
        matches!(self.library.shown, Shown::Tracks { .. })
    }

    /// Show a base view, restoring a listing's last window when `(shown, local_only)`
    /// still matches.
    pub(crate) fn show(&mut self, shown: Shown, local_only: bool) {
        if self.library.same_spec(&shown, local_only) {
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
            if let Some(mut remembered) = self.left.remove(&view)
                && remembered.same_spec(&shown, local_only)
            {
                if remembered.range.start == 0 && remembered.range.len() > self.window_len {
                    remembered.range = 0..self.window_len;
                }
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

    /// Make the listing the one the stack shown asks for, if it is not
    /// already: `show` bumps the version only then. Without `restore`, the
    /// listing starts at its top rows instead of the window it was left
    /// with, even if it is the one already listed.
    pub(crate) fn follow_stack(&mut self, restore: bool, shown: impl FnOnce(RequestType) -> Shown) {
        let Some(request) = self.navigation.listing() else {
            return;
        };
        if !restore {
            self.left.remove(&request);
            let top = 0..self.window_len;
            if request == self.library.request() {
                if self.library.range != top {
                    self.library.range = top;
                    self.version = CatalogVersion::next();
                }
                return;
            }
        }
        if request != self.library.request() {
            self.show(shown(request), self.library.local_only);
        }
    }

    /// `SetRange`: dropped unless `version` matches the current catalog state,
    /// so a late request from an earlier view or order never overwrites the
    /// current listing's window.
    pub(crate) fn set_range(&mut self, version: CatalogVersion, range: Range<usize>) {
        if self.library.shown != Shown::Home && self.version == version {
            self.library.range = range;
        }
    }
}

#[cfg(test)]
mod tests;
