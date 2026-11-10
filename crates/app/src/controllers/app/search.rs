use crate::modes::app::AppState;
use crate::{
    AppError, SearchAlbumViewModel, SearchArtistViewModel, SearchPaletteViewModel,
    SearchTrackViewModel,
};

use super::catalog::{self, TRACK_ARTWORK_EDGE_PX};

/// How many of each kind the palette asks for.
const PALETTE_LIMIT: usize = 64;

/// Search the library for `text` and publish what is found, with the text.
/// Listings keep their filter.
pub(crate) async fn palette(state: &AppState, text: String) -> Result<(), AppError> {
    let library = &state.library;
    let found = library
        .catalog
        .search(&text, PALETTE_LIMIT)
        .await
        .map_err(|error| AppError::new(format!("catalog error: {error}")))?;
    let covers = found
        .albums
        .iter()
        .filter_map(|album| album.cover_art.as_ref())
        .chain(
            found
                .tracks
                .iter()
                .filter_map(|track| track.cover_art.as_ref()),
        );
    let local = library.local_files(covers).await?;
    let artwork = |blob: Option<&tape_core::BlobId>| {
        library.artwork_path_for_view(blob, local.path(blob), TRACK_ARTWORK_EDGE_PX)
    };
    let view = SearchPaletteViewModel {
        query: text,
        artists: found
            .artists
            .iter()
            .map(|artist| SearchArtistViewModel {
                id: artist.id.clone(),
                name: artist.name.clone(),
            })
            .collect(),
        albums: found
            .albums
            .iter()
            .map(|album| SearchAlbumViewModel {
                id: album.id.clone(),
                title: album.title.clone(),
                artist: album.artist.clone(),
                artwork_path: artwork(album.cover_art.as_ref()),
            })
            .collect(),
        tracks: found
            .tracks
            .iter()
            .map(|track| SearchTrackViewModel {
                id: track.id.clone(),
                title: track.title.clone(),
                artist: track.artist.clone(),
                artist_id: track.artist_id.clone(),
                album_id: track.album_id.clone(),
                artwork_path: artwork(track.cover_art.as_ref()),
            })
            .collect(),
    };
    state.publish_search_palette(view);
    Ok(())
}

/// Show only what is on this device, in the library listings.
pub(crate) async fn set_local_only(state: &AppState, local_only: bool) -> Result<(), AppError> {
    state.update_catalog_state(|catalog| catalog.set_local_only(local_only));
    catalog::reload(state).await
}
