//! The artists of a track: an ordered list, one replicated value (ADR 0017).

use serde::{Deserialize, Serialize};
use std::fmt;

use super::operation::MAX_TEXT_BYTES;

/// Most artists one track lists.
pub const MAX_TRACK_ARTISTS: usize = 8;

/// What a track with no artist is shown as.
pub const UNKNOWN_ARTIST: &str = "Unknown artist";

/// One artist of a track: its name and an optional explicit sort name.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct TrackArtist {
    pub name: String,
    pub sort_name: Option<String>,
}

impl TrackArtist {
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            sort_name: None,
        }
    }
}

/// The artists of a track: 0 to [`MAX_TRACK_ARTISTS`] entries, no name twice.
/// An empty list is the unknown artist.
///
/// Only [`TrackArtists::new`] and [`TrackArtists::validate`] check the rules;
/// [`TrackArtists::one`] and [`TrackArtists::rename`] leave that to
/// `Operation::validate`, which every written operation goes through.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub struct TrackArtists(Vec<TrackArtist>);

impl TrackArtists {
    pub fn new(artists: Vec<TrackArtist>) -> Result<Self, InvalidTrackArtists> {
        let artists = Self(artists);
        artists.validate()?;
        Ok(artists)
    }

    /// A list of one artist without a sort name.
    pub fn one(name: impl Into<String>) -> Self {
        Self(vec![TrackArtist::new(name)])
    }

    pub fn validate(&self) -> Result<(), InvalidTrackArtists> {
        if self.0.len() > MAX_TRACK_ARTISTS {
            return Err(InvalidTrackArtists::TooMany(self.0.len()));
        }
        for (index, artist) in self.0.iter().enumerate() {
            if artist.name.trim().is_empty() {
                return Err(InvalidTrackArtists::BlankName);
            }
            if artist
                .sort_name
                .as_deref()
                .is_some_and(|sort| sort.trim().is_empty())
            {
                return Err(InvalidTrackArtists::BlankSortName);
            }
            if self.0[..index]
                .iter()
                .any(|other| other.name == artist.name)
            {
                return Err(InvalidTrackArtists::DuplicateName(artist.name.clone()));
            }
        }
        let bytes: usize = self
            .0
            .iter()
            .map(|artist| artist.name.len() + artist.sort_name.as_deref().map_or(0, str::len))
            .sum();
        if bytes > 2 * MAX_TEXT_BYTES {
            return Err(InvalidTrackArtists::TooLarge(bytes));
        }
        Ok(())
    }

    pub fn iter(&self) -> std::slice::Iter<'_, TrackArtist> {
        self.0.iter()
    }

    pub fn as_slice(&self) -> &[TrackArtist] {
        &self.0
    }

    pub fn names(&self) -> impl Iterator<Item = &str> {
        self.0.iter().map(|artist| artist.name.as_str())
    }

    pub fn first(&self) -> Option<&TrackArtist> {
        self.0.first()
    }

    pub fn len(&self) -> usize {
        self.0.len()
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub fn contains(&self, name: &str) -> bool {
        self.names().any(|other| other == name)
    }

    /// Renames the artist `from` to `to`, keeping its sort name. When `to` is
    /// already in the list, the entry merges into it: the existing one stays
    /// where it is. Returns whether the list changed.
    pub fn rename(&mut self, from: &str, to: &str) -> bool {
        if from == to {
            return false;
        }
        let Some(index) = self.0.iter().position(|artist| artist.name == from) else {
            return false;
        };
        if self.contains(to) {
            self.0.remove(index);
        } else {
            self.0[index].name = to.to_owned();
        }
        true
    }

    /// Sets the sort name of the artist `name`, if the list has it.
    pub fn set_sort_name(&mut self, name: &str, sort_name: Option<String>) {
        if let Some(artist) = self.0.iter_mut().find(|artist| artist.name == name) {
            artist.sort_name = sort_name;
        }
    }

    /// The names joined with ", ", the last two with " & ": "Burial, Four
    /// Tet & Thom Yorke". [`UNKNOWN_ARTIST`] when empty.
    pub fn display(&self) -> String {
        self.to_string()
    }
}

impl<'a> IntoIterator for &'a TrackArtists {
    type Item = &'a TrackArtist;
    type IntoIter = std::slice::Iter<'a, TrackArtist>;

    fn into_iter(self) -> Self::IntoIter {
        self.0.iter()
    }
}

impl fmt::Display for TrackArtists {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.0.is_empty() {
            return f.write_str(UNKNOWN_ARTIST);
        }
        let names: Vec<&str> = self.0.iter().map(|artist| artist.name.as_str()).collect();
        f.write_str(&join_artist_names(&names))
    }
}

/// Artist names as a credit reads them: "A", "A & B", "A, B & C".
pub fn join_artist_names(names: &[&str]) -> String {
    match names {
        [] => String::new(),
        [name] => (*name).to_owned(),
        [first @ .., last] => format!("{} & {last}", first.join(", ")),
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InvalidTrackArtists {
    TooMany(usize),
    BlankName,
    BlankSortName,
    DuplicateName(String),
    /// Names and sort names together exceed twice [`MAX_TEXT_BYTES`].
    TooLarge(usize),
}

impl fmt::Display for InvalidTrackArtists {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::TooMany(len) => write!(f, "{len} artists exceed {MAX_TRACK_ARTISTS}"),
            Self::BlankName => f.write_str("an artist name is empty or whitespace-only"),
            Self::BlankSortName => f.write_str("an artist sort name is empty or whitespace-only"),
            Self::DuplicateName(name) => write!(f, "artist {name:?} appears twice"),
            Self::TooLarge(len) => {
                write!(
                    f,
                    "artist texts of {len} bytes exceed {}",
                    2 * MAX_TEXT_BYTES
                )
            }
        }
    }
}

impl std::error::Error for InvalidTrackArtists {}

#[cfg(test)]
mod tests {
    use super::*;

    fn artists(names: &[&str]) -> TrackArtists {
        TrackArtists::new(names.iter().map(|name| TrackArtist::new(*name)).collect()).unwrap()
    }

    #[test]
    fn display_joins_the_last_two_with_an_ampersand() {
        assert_eq!(artists(&[]).display(), "Unknown artist");
        assert_eq!(artists(&["A"]).display(), "A");
        assert_eq!(artists(&["A", "B"]).display(), "A & B");
        assert_eq!(artists(&["A", "B", "C"]).display(), "A, B & C");
        assert_eq!(artists(&["A", "B", "C", "D"]).display(), "A, B, C & D");
    }

    #[test]
    fn validation() {
        let names = |n: usize| (0..n).map(|i| TrackArtist::new(format!("a{i}"))).collect();
        assert!(TrackArtists::new(names(8)).is_ok());
        assert_eq!(
            TrackArtists::new(names(9)),
            Err(InvalidTrackArtists::TooMany(9))
        );
        assert_eq!(
            TrackArtists::new(vec![TrackArtist::new("A"), TrackArtist::new("A")]),
            Err(InvalidTrackArtists::DuplicateName("A".into()))
        );
        assert_eq!(
            TrackArtists::new(vec![TrackArtist::new(" ")]),
            Err(InvalidTrackArtists::BlankName)
        );
        assert_eq!(
            TrackArtists::new(vec![TrackArtist {
                name: "A".into(),
                sort_name: Some("".into())
            }]),
            Err(InvalidTrackArtists::BlankSortName)
        );
        let big = "x".repeat(MAX_TEXT_BYTES);
        assert!(
            TrackArtists::new(vec![
                TrackArtist::new(big.clone()),
                TrackArtist::new(format!("y{big}"))
            ])
            .is_err()
        );
    }

    #[test]
    fn rename_keeps_the_sort_name_and_merges_duplicates() {
        let mut list = TrackArtists::new(vec![
            TrackArtist::new("A"),
            TrackArtist {
                name: "B".into(),
                sort_name: Some("Bee".into()),
            },
            TrackArtist::new("C"),
        ])
        .unwrap();
        assert!(list.rename("B", "D"));
        assert_eq!(list.display(), "A, D & C");
        assert_eq!(list.as_slice()[1].sort_name.as_deref(), Some("Bee"));
        assert!(list.rename("D", "C"));
        assert_eq!(list.display(), "A & C");
        assert!(!list.rename("Z", "Y"));
    }
}
