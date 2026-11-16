//! `listing_views`: per tag selection, the listing it last showed and the sort
//! of each listing. The text the columns hold stays in this file; the rest of
//! the app sees only typed values.

use super::ConfigStore;
use crate::state::catalog_state::ListingKind;
use crate::{
    AlbumSortAttribute, AlbumSortSpec, AppResult, SortOrder, TrackSortAttribute, TrackSortSpec,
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

/// A sort is kept as tokens `<name><+|->` joined by commas, `+` ascending
/// (`artist+,year+,album+,track+`).
fn encode_sort<const N: usize>(parts: [(&str, SortOrder); N]) -> String {
    let token = |(name, order): (&str, SortOrder)| {
        let sign = if order == SortOrder::Up { '+' } else { '-' };
        format!("{name}{sign}")
    };
    parts.map(token).join(",")
}

/// The attributes of `text`, read by `attribute`; `None` unless there are
/// exactly `N` readable ones.
fn decode_sort<T, const N: usize>(
    text: &str,
    attribute: impl Fn(&str, SortOrder) -> Option<T>,
) -> Option<[T; N]> {
    let token = |token: &str| match token.strip_suffix('+') {
        Some(name) => attribute(name, SortOrder::Up),
        None => attribute(token.strip_suffix('-')?, SortOrder::Down),
    };
    let attributes: Option<Vec<T>> = text.split(',').map(token).collect();
    attributes?.try_into().ok()
}

fn encode_track_sort(sort: &TrackSortSpec) -> String {
    encode_sort(sort.map(|attribute| match attribute {
        TrackSortAttribute::TagOrder => ("tag", SortOrder::Up),
        TrackSortAttribute::Title(order) => ("title", order),
        TrackSortAttribute::Artist(order) => ("artist", order),
        TrackSortAttribute::Album(order) => ("album", order),
        TrackSortAttribute::Year(order) => ("year", order),
        TrackSortAttribute::TrackNumber(order) => ("track", order),
        TrackSortAttribute::Duration(order) => ("duration", order),
    }))
}

fn decode_track_sort(text: &str) -> Option<TrackSortSpec> {
    decode_sort(text, |name, order| match name {
        "tag" if order == SortOrder::Up => Some(TrackSortAttribute::TagOrder),
        "title" => Some(TrackSortAttribute::Title(order)),
        "artist" => Some(TrackSortAttribute::Artist(order)),
        "album" => Some(TrackSortAttribute::Album(order)),
        "year" => Some(TrackSortAttribute::Year(order)),
        "track" => Some(TrackSortAttribute::TrackNumber(order)),
        "duration" => Some(TrackSortAttribute::Duration(order)),
        _ => None,
    })
}

fn encode_album_sort(sort: &AlbumSortSpec) -> String {
    encode_sort(sort.map(|attribute| match attribute {
        AlbumSortAttribute::Title(order) => ("title", order),
        AlbumSortAttribute::Artist(order) => ("artist", order),
        AlbumSortAttribute::Year(order) => ("year", order),
    }))
}

fn decode_album_sort(text: &str) -> Option<AlbumSortSpec> {
    decode_sort(text, |name, order| match name {
        "title" => Some(AlbumSortAttribute::Title(order)),
        "artist" => Some(AlbumSortAttribute::Artist(order)),
        "year" => Some(AlbumSortAttribute::Year(order)),
        _ => None,
    })
}

#[cfg(test)]
mod tests;
