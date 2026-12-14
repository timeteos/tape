//! The page stacks (`tape_app::Navigation`) and the album or artist on top of
//! the stack shown (`tape_app::Detail`).

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use tape_app::{
    Detail, DetailViewModel, Entry, EntryId, Navigation, NavigationVersion, Route, StackId,
};

use crate::MobileBridgeResult;
use crate::dto::{AlbumDetailDto, ArtistDetailDto, LibraryGroupByDto};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum StackDto {
    Home,
    Library,
    Search,
    Picker,
}

impl StackDto {
    const ALL: [Self; 4] = [Self::Home, Self::Library, Self::Search, Self::Picker];
}

impl From<StackDto> for StackId {
    fn from(value: StackDto) -> Self {
        match value {
            StackDto::Home => Self::Home,
            StackDto::Library => Self::Library,
            StackDto::Search => Self::Search,
            StackDto::Picker => Self::Picker,
        }
    }
}

/// The desktop's stack is not the phone's: it has no name here.
impl TryFrom<StackId> for StackDto {
    type Error = ();

    fn try_from(value: StackId) -> Result<Self, ()> {
        match value {
            StackId::Home => Ok(Self::Home),
            StackId::Library => Ok(Self::Library),
            StackId::Search => Ok(Self::Search),
            StackId::Picker => Ok(Self::Picker),
            StackId::Desktop => Err(()),
        }
    }
}

/// What a page shows: `{"kind": "album", "id": …}`, `artist`, `tag`, or
/// `{"kind": "listing", "group": "track" | "album" | "artist"}`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(
    rename_all = "camelCase",
    rename_all_fields = "camelCase",
    tag = "kind"
)]
pub enum RouteDto {
    Album { id: String },
    Artist { id: String },
    Tag { id: String },
    Listing { group: LibraryGroupByDto },
}

impl From<RouteDto> for Route {
    fn from(value: RouteDto) -> Self {
        match value {
            RouteDto::Album { id } => Self::Album(id.into()),
            RouteDto::Artist { id } => Self::Artist(id.into()),
            RouteDto::Tag { id } => Self::Tag(id.into()),
            RouteDto::Listing { group } => Self::Listing(group.into()),
        }
    }
}

impl From<Route> for RouteDto {
    fn from(value: Route) -> Self {
        match value {
            Route::Album(id) => Self::Album { id: id.0 },
            Route::Artist(id) => Self::Artist { id: id.0 },
            Route::Tag(id) => Self::Tag { id: id.0 },
            Route::Listing(group) => Self::Listing {
                group: group.into(),
            },
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EntryDto {
    pub id: u64,
    pub route: RouteDto,
    pub title: String,
    pub track: Option<String>,
}

impl From<Entry> for EntryDto {
    fn from(value: Entry) -> Self {
        Self {
            id: value.id.0,
            route: value.route.into(),
            title: value.title,
            track: value.track.map(|track| track.0),
        }
    }
}

/// Every stack, bottom entry first, under its name (`home`, `library`,
/// `search`, `picker`), its version, and the one shown.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NavigationDto {
    pub stacks: BTreeMap<StackDto, Vec<EntryDto>>,
    /// Each stack's version, sent back by `Push` on it.
    pub versions: BTreeMap<StackDto, NavigationVersion>,
    pub shown: Option<StackDto>,
}

impl From<Navigation> for NavigationDto {
    fn from(value: Navigation) -> Self {
        let stacks = StackDto::ALL.into_iter();
        Self {
            stacks: stacks
                .clone()
                .map(|stack| {
                    let entries = value.stack(stack.into()).iter().cloned();
                    (stack, entries.map(EntryDto::from).collect())
                })
                .collect(),
            versions: stacks
                .map(|stack| (stack, value.version(stack.into())))
                .collect(),
            shown: value.shown.and_then(|shown| StackDto::try_from(shown).ok()),
        }
    }
}

/// An album or artist, loaded, with the entry it is the page of.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DetailDto {
    pub entry: u64,
    pub item: DetailItemDto,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", tag = "kind")]
pub enum DetailItemDto {
    Album(AlbumDetailDto),
    Artist(ArtistDetailDto),
}

impl TryFrom<Detail> for DetailDto {
    type Error = crate::MobileBridgeError;

    fn try_from(value: Detail) -> MobileBridgeResult<Self> {
        let EntryId(entry) = value.entry;
        Ok(Self {
            entry,
            item: match value.item {
                DetailViewModel::Album(album) => DetailItemDto::Album(album.try_into()?),
                DetailViewModel::Artist(artist) => DetailItemDto::Artist(artist.try_into()?),
            },
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn navigation_is_every_stack_by_name_and_a_route_reads_its_kind() {
        let navigation = NavigationDto::from(Navigation::default());
        let json = serde_json::to_value(navigation).unwrap();
        assert_eq!(json["shown"], serde_json::Value::Null);
        for stack in ["home", "library", "search", "picker"] {
            assert_eq!(json["stacks"][stack], serde_json::json!([]));
            assert!(json["versions"][stack].is_string());
        }
        let route: RouteDto =
            serde_json::from_str(r#"{"kind":"listing","group":"artist"}"#).unwrap();
        assert_eq!(
            Route::from(route),
            Route::Listing(tape_app::GroupBy::Artist)
        );
        let entry = EntryDto::from(Entry {
            id: EntryId(7),
            route: Route::Tag("tag:a".into()),
            title: "A".into(),
            track: None,
        });
        assert_eq!(
            serde_json::to_value(entry).unwrap(),
            serde_json::json!({"id": 7, "route": {"kind": "tag", "id": "tag:a"}, "title": "A", "track": null})
        );
    }
}
