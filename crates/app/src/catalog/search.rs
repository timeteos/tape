use tape_catalog::{SearchItem, SearchResult};

use crate::state::app::AppState;
use crate::{
    AppError, SearchAlbumViewModel, SearchArtistViewModel, SearchPaletteViewModel,
    SearchResultViewModel, SearchTrackViewModel,
};

/// How many results the palette asks for.
const PALETTE_LIMIT: usize = 64;

/// Record a clicked search item and refresh the palette history.
pub(crate) async fn record_history(state: &AppState, item: SearchItem) -> Result<(), AppError> {
    state.library.catalog.record_search_history(&item).await?;
    state.projections().refresh_search();
    Ok(())
}

/// Clear this device's search history and refresh the palette history.
pub(crate) async fn clear_history(state: &AppState) -> Result<(), AppError> {
    state.library.catalog.clear_search_history().await?;
    state.projections().refresh_search();
    Ok(())
}

/// Search the text shown again (its results say what is on this device),
/// or, with no text, reload the recent history alone.
pub(crate) async fn refresh(state: &AppState) -> Result<(), AppError> {
    let query = state.search_palette.read(|palette| palette.query.clone());
    if !query.is_empty() {
        return palette(state, query).await;
    }
    let recent = state.library.catalog.search_history().await?;
    let history = to_view_models(state, recent).await?;
    let mut next = state.search_palette.read(Clone::clone);
    next.history = history;
    state.search_palette.publish(next);
    Ok(())
}

/// Search the library for `text` and publish what is found, with the text and
/// this device's recent search history. Listings keep their filter.
pub(crate) async fn palette(state: &AppState, text: String) -> Result<(), AppError> {
    let library = &state.library;
    let found = library.catalog.search(&text, PALETTE_LIMIT).await?;
    let recent = library.catalog.search_history().await?;
    let found_len = found.len();
    let mut combined = found;
    combined.extend(recent);
    let mut views = to_view_models(state, combined).await?;
    let history = views.split_off(found_len);
    state.search_palette.publish(SearchPaletteViewModel {
        query: text,
        results: views,
        history,
    });
    Ok(())
}

async fn to_view_models(
    state: &AppState,
    hits: Vec<SearchResult>,
) -> Result<Vec<SearchResultViewModel>, AppError> {
    if hits.is_empty() {
        return Ok(Vec::new());
    }
    let library = &state.library;
    let reports = if let Some(device) = state.read_catalog_state(|v| v.availability_device) {
        let mut blobs = Vec::new();
        let mut albums = Vec::new();
        for hit in &hits {
            match hit {
                SearchResult::Track(t) => blobs.push(t.blob_id),
                SearchResult::Album(a) => albums.push(a.id.clone()),
                _ => {}
            }
        }
        Some(
            library
                .catalog
                .reported_availability(device, &blobs, &albums, &[], None)
                .await?,
        )
    } else {
        None
    };
    let artist_ids: Vec<_> = hits
        .iter()
        .filter_map(|hit| match hit {
            SearchResult::Artist(artist) => Some(artist.id.clone()),
            _ => None,
        })
        .collect();
    let artist_images = if artist_ids.is_empty() {
        std::collections::HashMap::new()
    } else {
        library.catalog.artist_images_by_ids(&artist_ids).await?
    };
    // The covers, artist photos, and the tracks' audio files: what of them is on this device.
    let files = hits
        .iter()
        .flat_map(|hit| match hit {
            SearchResult::Album(album) => [album.cover_art.as_ref(), None],
            SearchResult::Track(track) => [track.cover_art.as_ref(), Some(&track.blob_id)],
            SearchResult::Artist(artist) => [
                artist_images
                    .get(&artist.id)
                    .and_then(|imgs| imgs.image.as_ref()),
                None,
            ],
        })
        .flatten();
    let local = library.local_files(files).await?;
    let mut lookup = library.artwork_lookup();
    let mut artwork = |blob: Option<&tape_core::BlobId>| lookup.get(blob, &local);
    Ok(hits
        .into_iter()
        .map(|hit| match hit {
            SearchResult::Artist(artist) => {
                let blob = artist_images
                    .get(&artist.id)
                    .and_then(|imgs| imgs.image.as_ref());
                SearchResultViewModel::Artist(SearchArtistViewModel {
                    artwork: artwork(blob),
                    id: artist.id,
                    name: artist.name,
                })
            }
            SearchResult::Album(album) => SearchResultViewModel::Album(SearchAlbumViewModel {
                playable_on: reports
                    .as_ref()
                    .filter(|r| r.albums.get(&album.id).is_some_and(|n| *n > 0))
                    .map(|r| r.device),
                id: album.id,
                title: album.title,
                artist: album.artist,
                year: album.year,
                artwork: artwork(album.cover_art.as_ref()),
            }),
            SearchResult::Track(track) => SearchResultViewModel::Track(SearchTrackViewModel {
                playable_on: reports
                    .as_ref()
                    .filter(|r| r.blobs.contains(&track.blob_id))
                    .map(|r| r.device),
                local: local.path(Some(&track.blob_id)).is_some(),
                id: track.id,
                title: track.title,
                artist: track.artists.display(),
                artists: tape_catalog::artist_links(&track.artists),
                album_id: track.album_id,
                album: track.album,
                duration_seconds: track.duration_seconds,
                artwork: artwork(track.cover_art.as_ref()),
            }),
        })
        .collect())
}
