use tape_catalog::AddTag;
use tape_core::{TagId, TrackId};
use uuid::Uuid;

use crate::managers::Library;
use crate::modes::app::AppState;
use crate::tape::TapeApp;
use crate::{AppError, AppResult, TagViewModel, TagsViewModel};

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
    refresh_tags(app, state)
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
    refresh_tags(app, state)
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
    refresh_tags(app, state)
}

pub(crate) fn delete(app: &TapeApp, state: &AppState, tag_id: TagId) -> Result<(), AppError> {
    ensure_tag_exists(app, state, &tag_id)?;

    app.inner
        ._runtime
        .block_on(state.library.catalog.delete_tag(tag_id))
        .map_err(catalog_error)?;
    refresh_tags(app, state)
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
    refresh_tags(app, state)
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
        selected_tags: Vec::new(),
    })
}

fn refresh_tags(app: &TapeApp, state: &AppState) -> Result<(), AppError> {
    let selected_tags = state.current_tags().selected_tags;
    let mut tags = app.inner._runtime.block_on(tags_view(&state.library))?;
    tags.selected_tags = selected_tags
        .into_iter()
        .filter(|selected| tags.tags.iter().any(|tag| tag.id == *selected))
        .collect();
    state.publish_tags(tags);
    Ok(())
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
