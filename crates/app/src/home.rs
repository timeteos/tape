//! The home page: what was played, imported and tagged lately, over the whole
//! library. It is its own state and view beside the catalog: `AppState::home_shown`
//! says whether it is shown, `AppState::home` is its view, `None` while it is not.
//! It touches neither the catalog state nor the tag selection.
//!
//! One task per session computes the view when the library's data changed or a
//! play was recorded, and only while the page is shown.

use std::time::{SystemTime, UNIX_EPOCH};

use tape_core::ops::PlaySource;
use tape_core::{AlbumGroup, AlbumGroupQuery, TagId, TagQuery, TrackFilter};

use crate::catalog::tags::tag_views;
use crate::catalog::{ALBUM_ARTWORK_EDGE_PX, album_rows};
use crate::state::app::AppState;
use crate::store::Library;
use crate::{
    AppResult, DatedAlbumViewModel, HOME_ITEMS, HomeViewModel, PlayedArtistViewModel, PlayedItem,
    PlayedViewModel,
};

/// An album is forgotten when none of its tracks was played for this long
/// (30 days, in milliseconds).
const FORGOTTEN_AFTER_MS: i64 = 30 * 24 * 60 * 60 * 1000;
/// An album is forgotten only if it was listened to as much as this many
/// plays of the whole album: an album played once is not listened a lot.
const FORGOTTEN_MIN_PLAYS: i64 = 2;

/// `ShowHome`: the home page is shown, and computed unless it already is.
pub(crate) fn show(state: &AppState) {
    // A page already shown with its view has nothing to compute again.
    let was_shown = state.home_shown.current();
    state.home_shown.publish(true);
    if !was_shown || state.home.current().is_none() {
        state.projections().home_changed();
    }
}

/// Home is left: the flag goes down and the view goes at once, so no view
/// outlives the page.
pub(crate) fn hide(state: &AppState) {
    state.home_shown.publish(false);
    state.home.publish(None);
}

/// Keeps the home view current while the page is shown.
pub(crate) async fn run(state: AppState) {
    loop {
        state.projections().home.notified().await;
        if let Err(error) = refresh(&state).await {
            state.publish_last_error(error);
        }
    }
}

/// Compute and publish the home view if the page is shown. It is published
/// only if the page is still shown, checked under the flag's lock, so a
/// hidden page never gets a view.
pub(crate) async fn refresh(state: &AppState) -> AppResult<()> {
    if !state.home_shown.current() {
        return Ok(());
    }
    let view = home_view(&state.library).await?;
    state.home_shown.read(|shown| {
        if *shown {
            state.home.publish(Some(view));
        }
    });
    Ok(())
}

/// What was played, imported and tagged lately, and what was listened to a
/// lot but not lately, over the whole library: at most `HOME_ITEMS` of each,
/// one simple read each.
pub(crate) async fn home_view(library: &Library) -> AppResult<HomeViewModel> {
    let added = dated_albums(library, library.catalog.recent_albums(HOME_ITEMS).await?).await?;
    let now_ms = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |since| since.as_millis() as i64);
    let forgotten = library
        .catalog
        .forgotten_albums(now_ms - FORGOTTEN_AFTER_MS, FORGOTTEN_MIN_PLAYS, HOME_ITEMS)
        .await?;
    let forgotten = dated_albums(library, forgotten).await?;
    let tags = library
        .catalog
        .tags(TagQuery {
            limit: Some(HOME_ITEMS),
            offset: None,
        })
        .await?;
    Ok(HomeViewModel {
        played: played(library).await?,
        // Every album has a track: no album, no track.
        library_is_empty: added.is_empty(),
        added,
        forgotten,
        tags: tag_views(library, tags).await?,
    })
}

/// Each album as a row, with the time the catalog gave it.
async fn dated_albums(
    library: &Library,
    albums: Vec<(AlbumGroup, i64)>,
) -> AppResult<Vec<DatedAlbumViewModel>> {
    let (groups, times): (Vec<_>, Vec<_>) = albums.into_iter().unzip();
    Ok(album_rows(library, groups)
        .await?
        .into_iter()
        .zip(times)
        .map(|(album, at_ms)| DatedAlbumViewModel { at_ms, album })
        .collect())
}

/// The latest play intents, each read as what it names. One that vanished
/// since the list was read is left out.
async fn played(library: &Library) -> AppResult<Vec<PlayedViewModel>> {
    let catalog = &library.catalog;
    let mut played = Vec::new();
    for (source, at_ms) in catalog.recent_play_intents(HOME_ITEMS).await? {
        let item = match source {
            PlaySource::Album(id) => {
                let groups = catalog
                    .album_groups(AlbumGroupQuery::new().tracks_matching(TrackFilter::album(id)))
                    .await?;
                album_rows(library, groups.into_iter().take(1).collect())
                    .await?
                    .pop()
                    .map(PlayedItem::Album)
            }
            PlaySource::Artist(id) => match catalog.artist(&id).await? {
                Some(artist) => {
                    let cover = catalog.artist_cover(&id).await?;
                    let local = library.local_files(cover.iter()).await?;
                    let files = catalog.artist_files(std::slice::from_ref(&id)).await?;
                    Some(PlayedItem::Artist(PlayedArtistViewModel {
                        files: files.get(&id).copied().unwrap_or_default(),
                        artwork_path: library.artwork_path_for_view(
                            cover.as_ref(),
                            local.path(cover.as_ref()),
                            ALBUM_ARTWORK_EDGE_PX,
                        ),
                        id,
                        name: artist.name,
                    }))
                }
                None => None,
            },
            PlaySource::Tag(id) => match catalog.tag(&TagId::from(id)).await? {
                Some(tag) => tag_views(library, vec![tag])
                    .await?
                    .pop()
                    .map(PlayedItem::Tag),
                None => None,
            },
        };
        played.extend(item.map(|item| PlayedViewModel { at_ms, item }));
    }
    Ok(played)
}
