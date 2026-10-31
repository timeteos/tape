use std::collections::HashSet;

use tape_catalog::AddTag;
use tape_core::{TagId, TrackId};
use uuid::Uuid;

use super::catalog;
use crate::managers::Library;
use crate::modes::app::AppState;
use crate::tape::TapeApp;
use crate::{
    AlbumSortAttribute, AppError, AppResult, CatalogFilter, CatalogGroupSort, CatalogQuery,
    CatalogViewModel, TagViewModel, TagsViewModel,
};

pub(crate) fn toggle_track_tag(
    app: &TapeApp,
    state: &AppState,
    track_id: TrackId,
    tag_id: TagId,
) -> Result<(), AppError> {
    // todo : lots of awaiting in this function, could be better
    app.inner._runtime.block_on(async {
        let tag = state
            .library
            .catalog
            .tag(&tag_id)
            .await
            .map_err(catalog_error)?;
        if tag.is_none() {
            return Err(AppError::new(format!("tag {} does not exist", tag_id.0)));
        }

        let track = state
            .library
            .catalog
            .track(&track_id)
            .await
            .map_err(catalog_error)?
            .ok_or_else(|| AppError::new(format!("track {} does not exist", track_id.0)))?;

        if track.tags.contains(&tag_id) {
            state
                .library
                .catalog
                .remove_tag_from_track(track_id, tag_id)
                .await
                .map_err(catalog_error)?;
        } else {
            state
                .library
                .catalog
                .add_tag_to_track(track_id, tag_id)
                .await
                .map_err(catalog_error)?;
        }
        Ok::<(), AppError>(())
    })?;
    refresh_tags_and_catalog(app, state)
}

pub(crate) fn create(
    app: &TapeApp,
    state: &AppState,
    name: String,
    track_id: Option<TrackId>,
) -> Result<(), AppError> {
    let name = tag_name(name)?;
    let tag_id = TagId(format!("tag:{}", Uuid::new_v4()));

    app.inner._runtime.block_on(async {
        state
            .library
            .catalog
            .add_tag(AddTag {
                tag_id: tag_id.clone(),
                name,
            })
            .await
            .map_err(catalog_error)?;

        if let Some(track_id) = track_id {
            state
                .library
                .catalog
                .add_tag_to_track(track_id, tag_id)
                .await
                .map_err(catalog_error)?;
        }

        Ok::<(), AppError>(())
    })?;
    refresh_tags_and_catalog(app, state)
}

pub(crate) fn rename(
    app: &TapeApp,
    state: &AppState,
    tag_id: TagId,
    name: String,
) -> Result<(), AppError> {
    let name = tag_name(name)?;
    ensure_tag_exists(app, state, &tag_id)?;

    app.inner
        ._runtime
        .block_on(state.library.catalog.rename_tag(tag_id, name))
        .map_err(catalog_error)?;
    refresh_tags_and_catalog(app, state)
}

pub(crate) fn delete(app: &TapeApp, state: &AppState, tag_id: TagId) -> Result<(), AppError> {
    ensure_tag_exists(app, state, &tag_id)?;

    app.inner
        ._runtime
        .block_on(state.library.catalog.delete_tag(tag_id))
        .map_err(catalog_error)?;
    refresh_tags_and_catalog(app, state)
}

pub(crate) fn add_tracks(
    app: &TapeApp,
    state: &AppState,
    tag_id: TagId,
    track_ids: Vec<TrackId>,
) -> Result<(), AppError> {
    if track_ids.is_empty() {
        return Ok(());
    }
    ensure_tag_exists(app, state, &tag_id)?;

    app.inner
        ._runtime
        .block_on(state.library.catalog.add_tag_to_tracks(track_ids, tag_id))
        .map_err(catalog_error)?;
    refresh_tags_and_catalog(app, state)
}

pub(crate) fn set_filter(
    app: &TapeApp,
    state: &AppState,
    tag_ids: Option<Vec<TagId>>,
) -> Result<(), AppError> {
    let valid_tag_ids = tag_ids.map(|tag_ids| {
        let known_tags: HashSet<_> = state
            .current_tags()
            .tags
            .into_iter()
            .map(|tag| tag.id)
            .collect();
        tag_ids
            .into_iter()
            .filter(|tag_id| known_tags.contains(tag_id))
            .collect()
    });

    state.update_tags(|tags| tags.selected_tags = valid_tag_ids);

    let query = current_catalog_query(state);
    let view = app
        .inner
        ._runtime
        .block_on(catalog::catalog_view(&state.library, query))?;
    state.publish_catalog(view);
    Ok(())
}

pub(crate) async fn tags_view(library: &Library) -> AppResult<TagsViewModel> {
    let tags = library.catalog.list_tags().await.map_err(catalog_error)?;
    Ok(TagsViewModel {
        tags: tags
            .into_iter()
            .map(|tag| TagViewModel {
                id: tag.id,
                name: tag.name,
            })
            .collect(),
        selected_tags: None,
    })
}

fn refresh_tags(app: &TapeApp, state: &AppState) -> Result<(), AppError> {
    let fresh = app.inner._runtime.block_on(tags_view(&state.library))?;
    // Keep the selection made by the user, minus tags that no longer exist,
    // in the same atomic update that installs the fresh tag list.
    state.update_tags(|tags| {
        let selected_tags = tags.selected_tags.take().map(|selected_tags| {
            selected_tags
                .into_iter()
                .filter(|selected| fresh.tags.iter().any(|tag| tag.id == *selected))
                .collect()
        });
        *tags = TagsViewModel {
            tags: fresh.tags,
            selected_tags,
        };
    });
    Ok(())
}

pub(crate) fn refresh_tags_and_catalog(app: &TapeApp, state: &AppState) -> Result<(), AppError> {
    refresh_tags(app, state)?;
    let query = current_catalog_query(state);
    let view = app
        .inner
        ._runtime
        .block_on(catalog::catalog_view(&state.library, query))?;
    state.publish_catalog(view);
    Ok(())
}

fn current_catalog_query(state: &AppState) -> CatalogQuery {
    match state.current_catalog() {
        CatalogViewModel::Tracks(view) => CatalogQuery {
            group_and_sort_by: CatalogGroupSort::Track(view.sort),
            filter: current_tag_filter(state),
            requested_range: view.visible_range,
        },
        CatalogViewModel::Albums(view) => CatalogQuery {
            group_and_sort_by: CatalogGroupSort::Album(view.sort),
            filter: current_tag_filter(state),
            requested_range: view.visible_range,
        },
        CatalogViewModel::Artists(view) => CatalogQuery {
            group_and_sort_by: CatalogGroupSort::Artist,
            filter: current_tag_filter(state),
            requested_range: view.visible_range,
        },
        CatalogViewModel::Album(view) => CatalogQuery {
            group_and_sort_by: CatalogGroupSort::Album(default_album_sort()),
            filter: CatalogFilter::Album(view.id),
            requested_range: 0..200,
        },
        CatalogViewModel::Artist(view) => CatalogQuery {
            group_and_sort_by: CatalogGroupSort::Artist,
            filter: CatalogFilter::Artist(view.id),
            requested_range: 0..200,
        },
    }
}

fn current_tag_filter(state: &AppState) -> CatalogFilter {
    CatalogFilter::Tags(
        state
            .current_tags()
            .selected_tags
            .map(|tags| tags.into_iter().collect::<HashSet<_>>()),
    )
}

fn default_album_sort() -> [AlbumSortAttribute; 2] {
    [Default::default(), Default::default()]
}

fn ensure_tag_exists(app: &TapeApp, state: &AppState, tag_id: &TagId) -> Result<(), AppError> {
    let exists = app
        .inner
        ._runtime
        .block_on(state.library.catalog.tag(tag_id))
        .map_err(catalog_error)?
        .is_some();
    if exists {
        Ok(())
    } else {
        Err(AppError::new(format!("tag {} does not exist", tag_id.0)))
    }
}

fn tag_name(name: String) -> Result<String, AppError> {
    let name = name.trim().to_owned();
    if name.is_empty() {
        Err(AppError::new("tag name cannot be empty"))
    } else {
        Ok(name)
    }
}

fn catalog_error(error: tape_catalog::CatalogError) -> AppError {
    AppError::new(format!("catalog error: {error}"))
}
