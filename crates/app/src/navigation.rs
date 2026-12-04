//! The page stacks (ADR 0016): what each app has opened over its screens.
//! Each method is one command; the projection resolves the top of the stack
//! shown (`projection::resolve_top`).

use std::collections::HashMap;

use tape_core::{AlbumId, ArtistId, TagId, TrackId};

use crate::{GroupBy, NavigationVersion, RequestType, TagSelection};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum StackId {
    Home,
    Library,
    Search,
    Picker,
    Desktop,
}

impl StackId {
    const ALL: [Self; 5] = [
        Self::Home,
        Self::Library,
        Self::Search,
        Self::Picker,
        Self::Desktop,
    ];
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Route {
    Album(AlbumId),
    Artist(ArtistId),
    Tag(TagId),
    Listing(GroupBy),
}

impl From<crate::Page> for Route {
    fn from(page: crate::Page) -> Self {
        match page {
            crate::Page::Album(id) => Self::Album(id),
            crate::Page::Artist(id) => Self::Artist(id),
        }
    }
}

/// Unique per push in the session.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct EntryId(pub u64);

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    pub id: EntryId,
    pub route: Route,
    /// The page's name, from what opened it, then from what the core loaded.
    pub title: String,
    /// The track a search result pointed at, shown highlighted.
    pub track: Option<TrackId>,
}

/// Every stack, top last, and the one shown.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Navigation {
    stacks: HashMap<StackId, Stack>,
    pub shown: Option<StackId>,
    next_entry: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Stack {
    /// Changes whenever an entry is added or removed, and only then (ADR
    /// 0015): `Push` carries it.
    version: NavigationVersion,
    entries: Vec<Entry>,
}

impl Stack {
    fn new() -> Self {
        Self {
            version: NavigationVersion::next(),
            entries: Vec::new(),
        }
    }

    fn changed(&mut self) {
        self.version = NavigationVersion::next();
    }
}

impl Default for Navigation {
    fn default() -> Self {
        Self {
            stacks: StackId::ALL.map(|id| (id, Stack::new())).into(),
            shown: None,
            next_entry: 0,
        }
    }
}

impl Navigation {
    pub fn stack(&self, stack: StackId) -> &[Entry] {
        &self.stacks[&stack].entries
    }

    /// The version of `stack`'s entries, which `Push` on it carries.
    pub fn version(&self, stack: StackId) -> NavigationVersion {
        self.stacks[&stack].version
    }

    /// The top entry of the stack shown.
    pub fn top(&self) -> Option<&Entry> {
        self.stack(self.shown?).last()
    }

    fn stack_mut(&mut self, stack: StackId) -> &mut Stack {
        self.stacks.get_mut(&stack).expect("every stack exists")
    }

    /// Push `route` on `stack` unless it is already on top: then that entry
    /// takes the new track and keeps its title. Returns whether it added an
    /// entry. Dropped unless `version` is the stack's.
    pub(crate) fn push(
        &mut self,
        version: NavigationVersion,
        stack: StackId,
        route: Route,
        title: String,
        track: Option<TrackId>,
    ) -> bool {
        let id = EntryId(self.next_entry);
        let stack = self.stack_mut(stack);
        if stack.version != version {
            return false;
        }
        if let Some(top) = stack.entries.last_mut()
            && top.route == route
        {
            top.track = track;
            return false;
        }
        stack.entries.push(Entry {
            id,
            route,
            title,
            track,
        });
        stack.changed();
        self.next_entry += 1;
        true
    }

    /// Remove `entry` and the entries over it; nothing if it is not in
    /// `stack`, so a second Back for the same page does nothing.
    pub(crate) fn close(&mut self, stack: StackId, entry: EntryId) {
        let stack = self.stack_mut(stack);
        if let Some(index) = stack.entries.iter().position(|e| e.id == entry) {
            stack.entries.truncate(index);
            stack.changed();
        }
    }

    pub(crate) fn close_all(&mut self, stack: StackId) {
        let stack = self.stack_mut(stack);
        if !stack.entries.is_empty() {
            stack.entries.clear();
            stack.changed();
        }
    }

    pub(crate) fn show(&mut self, stack: StackId) {
        self.shown = Some(stack);
    }

    /// Remove the top entry of the stack shown.
    pub(crate) fn pop_top(&mut self) {
        if let Some(shown) = self.shown {
            let stack = self.stack_mut(shown);
            if stack.entries.pop().is_some() {
                stack.changed();
            }
        }
    }

    /// The top entry, loaded: it takes this route (an album renamed) and
    /// title. The stack's version stays: its entries are the same.
    pub(crate) fn set_top(&mut self, route: Route, title: String) {
        if let Some(shown) = self.shown
            && let Some(top) = self.stack_mut(shown).entries.last_mut()
        {
            top.route = route;
            top.title = title;
        }
    }

    /// What the catalog lists for the stack shown: its topmost tag or
    /// listing; with none, Home for the Home stack. Otherwise the listing
    /// stays as it is.
    pub(crate) fn listing(&self) -> Option<RequestType> {
        let shown = self.shown?;
        let from_route = self.stack(shown).iter().rev().find_map(|e| match &e.route {
            Route::Tag(tag) => Some(RequestType::TagView(TagSelection::new(vec![tag.clone()]))),
            Route::Listing(group) => Some(RequestType::FullLibrary(*group)),
            Route::Album(_) | Route::Artist(_) => None,
        });
        from_route.or((shown == StackId::Home).then_some(RequestType::Home))
    }
}
