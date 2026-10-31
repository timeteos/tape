use std::collections::HashSet;

use tape_catalog::AddTag;
use tape_core::{TagId, TrackId};
use uuid::Uuid;

use super::catalog;
use crate::managers::Library;
use crate::modes::app::AppState;
use crate::{AppError, AppResult, TagViewModel, TagsViewModel};

pub(crate) async fn toggle_track_tag(
    state: &AppState,
    track_id: TrackId,
    tag_id: TagId,
) -> Result<(), AppError> {
    // todo : lots of awaiting in this function, could be better
    (async {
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
    })
    .await?;
    refresh_tags_and_catalog(state).await
}

pub(crate) async fn create(
    state: &AppState,
    name: String,
    track_id: Option<TrackId>,
) -> Result<(), AppError> {
    let name = tag_name(name)?;
    let tag_id = TagId(format!("tag:{}", Uuid::new_v4()));

    (async {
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
    })
    .await?;
    refresh_tags_and_catalog(state).await
}

pub(crate) async fn rename(state: &AppState, tag_id: TagId, name: String) -> Result<(), AppError> {
    let name = tag_name(name)?;
    ensure_tag_exists(state, &tag_id).await?;

    state
        .library
        .catalog
        .rename_tag(tag_id, name)
        .await
        .map_err(catalog_error)?;
    refresh_tags_and_catalog(state).await
}

pub(crate) async fn delete(state: &AppState, tag_id: TagId) -> Result<(), AppError> {
    ensure_tag_exists(state, &tag_id).await?;

    state
        .library
        .catalog
        .delete_tag(tag_id)
        .await
        .map_err(catalog_error)?;
    refresh_tags_and_catalog(state).await
}

pub(crate) async fn add_tracks(
    state: &AppState,
    tag_id: TagId,
    track_ids: Vec<TrackId>,
) -> Result<(), AppError> {
    if track_ids.is_empty() {
        return Ok(());
    }
    ensure_tag_exists(state, &tag_id).await?;

    state
        .library
        .catalog
        .add_tag_to_tracks(track_ids, tag_id)
        .await
        .map_err(catalog_error)?;
    refresh_tags_and_catalog(state).await
}

pub(crate) async fn set_filter(
    state: &AppState,
    tag_ids: Option<Vec<TagId>>,
) -> Result<(), AppError> {
    let known_tags: HashSet<_> = state
        .current_tags()
        .tags
        .into_iter()
        .map(|tag| tag.id)
        .collect();
    let valid_tag_ids = tag_ids.map(|tag_ids| {
        tag_ids
            .into_iter()
            .filter(|tag_id| known_tags.contains(tag_id))
            .collect()
    });

    state.update_catalog_state(|catalog| catalog.set_selected_tags(valid_tag_ids));
    catalog::reload(state).await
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

async fn refresh_tags(state: &AppState) -> Result<(), AppError> {
    let fresh = tags_view(&state.library).await?;
    // The selection lives in the catalog state; drop tags that no longer
    // exist there. The tag view's `selected_tags` is re-derived on reload.
    state.update_catalog_state(|catalog| {
        catalog.retain_tags(|selected| fresh.tags.iter().any(|tag| tag.id == *selected))
    });
    state.update_tags(|tags| tags.tags = fresh.tags);
    Ok(())
}

pub(crate) async fn refresh_tags_and_catalog(state: &AppState) -> Result<(), AppError> {
    refresh_tags(state).await?;
    catalog::reload(state).await
}

async fn ensure_tag_exists(state: &AppState, tag_id: &TagId) -> Result<(), AppError> {
    let exists = state
        .library
        .catalog
        .tag(tag_id)
        .await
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
