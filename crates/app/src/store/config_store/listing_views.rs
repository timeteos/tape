//! `listing_views`: per tag selection, the listing it last showed and the sort
//! of each listing. The text the columns hold stays in this file; the rest of
//! the app sees only typed values.

use serde::{Serialize, de::DeserializeOwned};
use tape_core::{SortOrder, TrackSort};

use super::ConfigStore;
use crate::state::catalog_state::ListingKind;
use crate::{AlbumSortSpec, AppError, AppResult, TrackSortSpec};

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
            album_sort: text(2)?.as_deref().and_then(decode_sort),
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
        self.set_listing_sort(selection, "track_sort", sort).await
    }

    pub(crate) async fn set_album_sort(
        &self,
        selection: &str,
        sort: &AlbumSortSpec,
    ) -> AppResult<()> {
        self.set_listing_sort(selection, "album_sort", sort).await
    }

    async fn set_listing_sort<K: Serialize>(
        &self,
        selection: &str,
        column: &str,
        sort: &[SortOrder<K>; 3],
    ) -> AppResult<()> {
        let text = serde_json::to_string(sort)
            .map_err(|error| AppError::Failed(format!("cannot encode listing sort: {error}")))?;
        self.set_listing_column(selection, column, &text).await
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

fn decode_sort<K: DeserializeOwned + PartialEq>(text: &str) -> Option<[SortOrder<K>; 3]> {
    let sort: [SortOrder<K>; 3] = serde_json::from_str(text).ok()?;
    let unique = sort.iter().enumerate().all(|(index, by)| {
        sort[..index]
            .iter()
            .all(|previous| previous.sort != by.sort)
    });
    unique.then_some(sort)
}

fn decode_track_sort(text: &str) -> Option<TrackSortSpec> {
    decode_sort(text).filter(|sort| {
        sort.iter()
            .all(|by| by.sort != TrackSort::TagOrder || by.ascending)
    })
}

#[cfg(test)]
mod tests;
