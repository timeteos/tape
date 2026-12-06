//! The home page: what was played, imported and tagged lately, over the whole
//! library.

use std::collections::HashMap;
use std::time::{SystemTime, UNIX_EPOCH};

use tape_core::ops::PlaySource;
use tape_core::{AlbumGroup, ArtistId, TagId, TagQuery};

use crate::catalog::tags::tag_views;
use crate::catalog::{ALBUM_ARTWORK_EDGE_PX, album_rows, join_task};
use crate::store::Library;
use crate::{
    AppResult, CatalogVersion, DatedAlbumViewModel, HOME_ITEMS, HomeViewModel,
    PlayedArtistViewModel, PlayedItem, PlayedViewModel,
};

/// An album is forgotten when none of its tracks was played for this long
/// (30 days, in milliseconds).
const FORGOTTEN_AFTER_MS: i64 = 30 * 24 * 60 * 60 * 1000;
/// An album is forgotten only if it was listened to as much as this many
/// plays of the whole album: an album played once is not listened a lot.
const FORGOTTEN_MIN_PLAYS: i64 = 2;

/// What was played, imported and tagged lately, and what was listened to a
/// lot but not lately, over the whole library: at most `HOME_ITEMS` of each,
/// one simple read each.
pub(crate) async fn home_view(
    library: &Library,
    version: CatalogVersion,
) -> AppResult<HomeViewModel> {
    let now_ms = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |since| since.as_millis() as i64);
    let read = library.clone();
    let added = tokio::spawn(async move {
        dated_albums(&read, read.catalog.recent_albums(HOME_ITEMS).await?).await
    });
    let read = library.clone();
    let forgotten = tokio::spawn(async move {
        dated_albums(
            &read,
            read.catalog
                .forgotten_albums(now_ms - FORGOTTEN_AFTER_MS, FORGOTTEN_MIN_PLAYS, HOME_ITEMS)
                .await?,
        )
        .await
    });
    let read = library.clone();
    let tags = tokio::spawn(async move {
        let tags = read
            .catalog
            .tags(TagQuery {
                limit: Some(HOME_ITEMS),
                offset: None,
            })
            .await?;
        tag_views(&read, tags).await
    });
    let played = played(library).await?;
    let (added, forgotten, tags) =
        tokio::try_join!(join_task(added), join_task(forgotten), join_task(tags),)?;
    let added = added?;
    Ok(HomeViewModel {
        version,
        played,
        // Every album has a track: no album, no track.
        library_is_empty: added.is_empty(),
        added,
        forgotten: forgotten?,
        tags: tags?,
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
    let intents = library.catalog.recent_play_intents(HOME_ITEMS).await?;
    let mut albums = Vec::new();
    let mut artists = Vec::new();
    let mut tags = Vec::new();
    for (source, _) in &intents {
        match source {
            PlaySource::Album(id) => albums.push(id.clone()),
            PlaySource::Artist(id) => artists.push(id.clone()),
            PlaySource::Tag(id) => tags.push(TagId::from(*id)),
        }
    }

    let read = library.clone();
    let albums = tokio::spawn(async move {
        let groups = read.catalog.albums_by_ids(&albums).await?;
        album_rows(&read, groups.into_values().collect()).await
    });
    let read = library.clone();
    let artists = tokio::spawn(async move { played_artists(&read, &artists).await });
    let tags = library.catalog.tags_by_ids(&tags).await?;
    let tags = tag_views(library, tags.into_values().collect()).await?;
    let mut albums: HashMap<_, _> = join_task(albums)
        .await??
        .into_iter()
        .map(|album| (album.id.clone(), album))
        .collect();
    let mut artists = join_task(artists).await??;
    let mut tags: HashMap<_, _> = tags.into_iter().map(|tag| (tag.id.clone(), tag)).collect();

    Ok(intents
        .into_iter()
        .filter_map(|(source, at_ms)| {
            let item = match source {
                PlaySource::Album(id) => PlayedItem::Album(albums.remove(&id)?),
                PlaySource::Artist(id) => PlayedItem::Artist(artists.remove(&id)?),
                PlaySource::Tag(id) => PlayedItem::Tag(tags.remove(&TagId::from(id))?),
            };
            Some(PlayedViewModel { at_ms, item })
        })
        .collect())
}

async fn played_artists(
    library: &Library,
    ids: &[ArtistId],
) -> AppResult<HashMap<ArtistId, PlayedArtistViewModel>> {
    let artists = library.catalog.artists_by_ids(ids).await?;
    let covers = library.catalog.artist_covers_by_ids(ids).await?;
    let images = library.catalog.artist_images_by_ids(ids).await?;
    let local = library
        .local_files(
            images
                .values()
                .flat_map(|imgs| imgs.image.iter().chain(imgs.banner.iter()))
                .chain(covers.values()),
        )
        .await?;
    let files = library.catalog.artist_files(ids).await?;
    let mut artwork = library.artwork_lookup(ALBUM_ARTWORK_EDGE_PX);
    Ok(artists
        .into_iter()
        .map(|(id, artist)| {
            let cover = images
                .get(&id)
                .and_then(|imgs| imgs.image.as_ref().or(imgs.banner.as_ref()))
                .or_else(|| covers.get(&id));
            let view = PlayedArtistViewModel {
                files: files.get(&id).copied().unwrap_or_default(),
                artwork_path: artwork.path(cover, local.path(cover)),
                id: id.clone(),
                name: artist.name,
            };
            (id, view)
        })
        .collect())
}
