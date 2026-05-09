#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum View {
    Player,
    Library,
    Tracklist,
    Search,
    Tags,
    Status,
    Replication,
    LibraryInfo,
}

impl View {
    pub const ALL: [Self; 8] = [
        Self::Player,
        Self::Library,
        Self::Tracklist,
        Self::Search,
        Self::Tags,
        Self::Status,
        Self::Replication,
        Self::LibraryInfo,
    ];

    pub const COUNT: u8 = Self::ALL.len() as u8;

    const fn bit(self) -> u16 {
        1u16 << (self as u8)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct DirtyView {
    bits: u16,
}

impl DirtyView {
    pub const NONE: Self = Self { bits: 0 };
    pub const ALL: Self = Self {
        bits: (1u16 << View::COUNT) - 1,
    };

    pub const fn new() -> Self {
        Self::NONE
    }

    pub const fn all() -> Self {
        Self::ALL
    }

    pub const fn from_view(view: View) -> Self {
        Self { bits: view.bit() }
    }

    pub const fn contains(self, view: View) -> bool {
        (self.bits & view.bit()) != 0
    }

    pub const fn with(mut self, view: View) -> Self {
        self.bits |= view.bit();
        self
    }

    pub const fn without(mut self, view: View) -> Self {
        self.bits &= !view.bit();
        self
    }

    pub const fn is_empty(self) -> bool {
        self.bits == 0
    }

    pub fn iter(self) -> impl Iterator<Item = View> {
        View::ALL
            .into_iter()
            .filter(move |view| self.contains(*view))
    }

    pub const fn player() -> Self {
        Self::from_view(View::Player)
    }

    pub const fn library() -> Self {
        Self::from_view(View::Library)
    }

    pub const fn tracklist() -> Self {
        Self::from_view(View::Tracklist)
    }

    pub const fn search() -> Self {
        Self::from_view(View::Search)
    }

    pub const fn tags() -> Self {
        Self::from_view(View::Tags)
    }

    pub const fn status() -> Self {
        Self::from_view(View::Status)
    }

    pub const fn replication() -> Self {
        Self::from_view(View::Replication)
    }

    pub const fn library_info() -> Self {
        Self::from_view(View::LibraryInfo)
    }

    pub const fn with_player(self) -> Self {
        self.with(View::Player)
    }

    pub const fn with_library(self) -> Self {
        self.with(View::Library)
    }

    pub const fn with_tracklist(self) -> Self {
        self.with(View::Tracklist)
    }

    pub const fn with_search(self) -> Self {
        self.with(View::Search)
    }

    pub const fn with_tags(self) -> Self {
        self.with(View::Tags)
    }

    pub const fn with_status(self) -> Self {
        self.with(View::Status)
    }

    pub const fn with_replication(self) -> Self {
        self.with(View::Replication)
    }

    pub const fn with_library_info(self) -> Self {
        self.with(View::LibraryInfo)
    }
}

impl From<View> for DirtyView {
    fn from(value: View) -> Self {
        Self::from_view(value)
    }
}

impl IntoIterator for DirtyView {
    type Item = View;
    type IntoIter = std::vec::IntoIter<View>;

    fn into_iter(self) -> Self::IntoIter {
        self.iter().collect::<Vec<_>>().into_iter()
    }
}
