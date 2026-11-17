//! `listing_views`: per tag selection, the listing it last showed and the sort
//! of each listing. The text the columns hold stays in this file; the rest of
//! the app sees only typed values.

use super::ConfigStore;
use crate::state::catalog_state::ListingKind;
use crate::{
    AlbumSortKey, AlbumSortSpec, AppResult, SortBy, SortOrder, TrackSortKey, TrackSortSpec,
};

/// What this device remembers of a selection's listing view. `None` for what
/// was never set, or text that cannot be read.
#[derive(Debug, Default)]
pub(crate) struct ListingView {
    pub(crate) kind: Option<ListingKind>,
    pub(crate) track_sort: Option<TrackSortSpec>,
    pub(crate) album_sort: Option<AlbumSortSpec>,
}

impl ConfigStore {
    /// The listing view of a tag selection (`catalog_state::selection_key`).
    pub(crate) async fn listing_view(&self, selection: &str) -> AppResult<ListingView> {
        let connection = self.connection.lock().await;
        let mut rows = connection
            .query(
                "SELECT shown, track_sort, album_sort FROM listing_views WHERE selection = ?1",
                [selection],
            )
            .await?;
        let Some(row) = rows.next().await? else {
            return Ok(ListingView::default());
        };
        let text = |index| row.get::<Option<String>>(index);
        Ok(ListingView {
            kind: text(0)?.as_deref().and_then(decode_kind),
            track_sort: text(1)?.as_deref().and_then(decode_track_sort),
            album_sort: text(2)?.as_deref().and_then(decode_album_sort),
        })
    }

    pub(crate) async fn set_listing_kind(
        &self,
        selection: &str,
        kind: ListingKind,
    ) -> AppResult<()> {
        self.set_listing_column(selection, "shown", encode_kind(kind))
            .await
    }

    pub(crate) async fn set_track_sort(
        &self,
        selection: &str,
        sort: &TrackSortSpec,
    ) -> AppResult<()> {
        self.set_listing_column(selection, "track_sort", &encode_track_sort(sort))
            .await
    }

    pub(crate) async fn set_album_sort(
        &self,
        selection: &str,
        sort: &AlbumSortSpec,
    ) -> AppResult<()> {
        self.set_listing_column(selection, "album_sort", &encode_album_sort(sort))
            .await
    }

    async fn set_listing_column(&self, selection: &str, column: &str, text: &str) -> AppResult<()> {
        self.write(
            &format!(
                "INSERT INTO listing_views (selection, {column}) VALUES (?1, ?2) \
                 ON CONFLICT(selection) DO UPDATE SET {column} = excluded.{column}"
            ),
            [selection, text],
        )
        .await?;
        Ok(())
    }
}

fn encode_kind(kind: ListingKind) -> &'static str {
    match kind {
        ListingKind::Tracks => "tracks",
        ListingKind::Albums => "albums",
        ListingKind::Artists => "artists",
    }
}

fn decode_kind(text: &str) -> Option<ListingKind> {
    match text {
        "tracks" => Some(ListingKind::Tracks),
        "albums" => Some(ListingKind::Albums),
        "artists" => Some(ListingKind::Artists),
        _ => None,
    }
}

const TRACK_KEYS: [(TrackSortKey, &str); 7] = [
    (TrackSortKey::TagOrder, "tag"),
    (TrackSortKey::Title, "title"),
    (TrackSortKey::Artist, "artist"),
    (TrackSortKey::Album, "album"),
    (TrackSortKey::Year, "year"),
    (TrackSortKey::TrackNumber, "track"),
    (TrackSortKey::Duration, "duration"),
];

const ALBUM_KEYS: [(AlbumSortKey, &str); 3] = [
    (AlbumSortKey::Title, "title"),
    (AlbumSortKey::Artist, "artist"),
    (AlbumSortKey::Year, "year"),
];

/// A sort is kept as tokens `<name><+|->` joined by commas, `+` ascending
/// (`artist+,year+,album+,track+`), by the names of `keys`.
fn encode_sort<K: Copy + PartialEq>(sort: &[SortBy<K>], keys: &[(K, &str)]) -> String {
    let token = |by: &SortBy<K>| {
        let name = keys
            .iter()
            .find(|(key, _)| *key == by.key)
            .map(|(_, name)| name);
        let sign = if by.order == SortOrder::Up { '+' } else { '-' };
        format!("{}{sign}", name.unwrap_or(&""))
    };
    sort.iter().map(token).collect::<Vec<_>>().join(",")
}

/// The sort `text` holds; `None` unless it has three tokens, all readable,
/// and none repeats a key.
fn decode_sort<K: Copy + PartialEq>(text: &str, keys: &[(K, &str)]) -> Option<[SortBy<K>; 3]> {
    let token = |token: &str| {
        let (name, order) = match token.strip_suffix('+') {
            Some(name) => (name, SortOrder::Up),
            None => (token.strip_suffix('-')?, SortOrder::Down),
        };
        let key = keys.iter().find(|(_, known)| *known == name)?.0;
        Some(SortBy { key, order })
    };
    let sort: Vec<SortBy<K>> = text.split(',').map(token).collect::<Option<_>>()?;
    let repeats = |at: usize| sort[..at].iter().any(|by| by.key == sort[at].key);
    let unique = (0..sort.len()).all(|at| !repeats(at));
    sort.try_into().ok().filter(|_| unique)
}

fn encode_track_sort(sort: &TrackSortSpec) -> String {
    encode_sort(sort, &TRACK_KEYS)
}

fn decode_track_sort(text: &str) -> Option<TrackSortSpec> {
    // A tag's order is never reversed.
    decode_sort(text, &TRACK_KEYS).filter(|sort| {
        sort.iter()
            .all(|by| by.key != TrackSortKey::TagOrder || by.order == SortOrder::Up)
    })
}

fn encode_album_sort(sort: &AlbumSortSpec) -> String {
    encode_sort(sort, &ALBUM_KEYS)
}

fn decode_album_sort(text: &str) -> Option<AlbumSortSpec> {
    decode_sort(text, &ALBUM_KEYS)
}

#[cfg(test)]
mod tests;
