use crate::app::AppState;
use crate::{
    AlbumViewModel, AlbumsViewModel, AppError, ArtistViewModel, ArtistsViewModel, CatalogFilter,
    CatalogGroupSort, CatalogQuery, CatalogViewModel, TracksViewModel,
};

pub(crate) fn set_query(state: &AppState, query: CatalogQuery) -> Result<(), AppError> {
    let _connection = state.library.connection.clone();

    let view = match query.filter {
        CatalogFilter::Album(id) => CatalogViewModel::Album(AlbumViewModel {
            id,
            name: String::new(),
            artist_name: String::new(),
            artwork_path: None,
            tracks: Vec::new(),
        }),
        CatalogFilter::Artist(id) => CatalogViewModel::Artist(ArtistViewModel {
            id,
            name: String::new(),
            albums: Vec::new(),
        }),
        CatalogFilter::Tags(_) => match query.group_and_sort_by {
            CatalogGroupSort::Track(sort) => CatalogViewModel::Tracks(TracksViewModel {
                sort,
                rows: Vec::new(),
                visible_range: query.requested_range,
            }),
            CatalogGroupSort::Album(sort) => CatalogViewModel::Albums(AlbumsViewModel {
                sort,
                rows: Vec::new(),
                visible_range: query.requested_range,
            }),
            CatalogGroupSort::Artist => CatalogViewModel::Artists(ArtistsViewModel {
                rows: Vec::new(),
                visible_range: query.requested_range,
            }),
        },
    };

    state.publish_catalog(view);
    Ok(())
}

pub(crate) fn refresh(state: &AppState) -> Result<(), AppError> {
    state.refresh();
    Ok(())
}
