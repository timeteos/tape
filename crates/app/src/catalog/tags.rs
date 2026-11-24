use std::collections::HashSet;

use tape_catalog::Tag;
use tape_core::ops::{MAX_TAG_NAME_CHARS, TagField, TagValue};
use tape_core::{AlbumId, TagId, TrackId};

use crate::state::app::AppState;
use crate::state::catalog_state::sorted_tags;
use crate::store::Library;
use crate::{
    AppError, AppResult, NewTagContent, TagCommand, TagViewModel, TagsViewModel, TrackTagsViewModel,
};

pub(crate) async fn handle(
    app: &crate::TapeApp,
    state: &AppState,
    command: TagCommand,
) -> AppResult<()> {
    match command {
        TagCommand::SetDescription {
            tag_id,
            description,
        } => {
            let value = normalize_description(description)?.map(TagValue::Description);
            edit_field(state, &tag_id, TagField::Description, value).await
        }
        TagCommand::SetImage { tag_id, image } => {
            let value = match image {
                Some(path) => {
                    let (blob, size) = app.prepare_image(path).await?;
                    Some(TagValue::Image { blob, size })
                }
                None => None,
            };
            edit_field(state, &tag_id, TagField::Image, value).await
        }
        TagCommand::LoadTrackTags(track_id) => load_track_tags(state, track_id).await,
        TagCommand::ToggleTrackTag { track_id, tag_id } => {
            toggle_track_tag(state, track_id, tag_id).await
        }
        TagCommand::CreateTag { name, with } => create(state, name, with).await,
        TagCommand::RenameTag { tag_id, name } => rename(state, tag_id, name).await,
        TagCommand::DeleteTag { tag_id } => delete(state, tag_id).await,
        TagCommand::AddTracksToTag { tag_id, track_ids } => {
            add_tracks(state, tag_id, track_ids).await
        }
        TagCommand::AddAlbumToTag { tag_id, album_id } => {
            let track_ids = album_track_ids(state, &album_id).await?;
            add_tracks(state, tag_id, track_ids).await
        }
        TagCommand::MoveTracks {
            tag_id,
            track_ids,
            placement,
        } => {
            state
                .library
                .catalog
                .move_tracks_in_tag(&tag_id, &track_ids, &placement)
                .await?;
            state.data_changed();
            Ok(())
        }
    }
}

pub(crate) async fn toggle_track_tag(
    state: &AppState,
    track_id: TrackId,
    tag_id: TagId,
) -> Result<(), AppError> {
    // todo : lots of awaiting in this function, could be better
    ensure_tag_exists(state, &tag_id).await?;

    let track_tags = state.library.catalog.track_tags(&track_id).await?;

    if track_tags.contains(&tag_id) {
        state
            .library
            .catalog
            .remove_tag_from_track(&tag_id, &track_id)
            .await?;
    } else {
        state
            .library
            .catalog
            .add_tag_to_tracks(&tag_id, &[track_id])
            .await?;
    }
    state.data_changed();
    Ok(())
}

async fn album_track_ids(state: &AppState, album_id: &AlbumId) -> AppResult<Vec<TrackId>> {
    let rows = (state.library.catalog)
        .track_view_rows(super::album_tracks(album_id))
        .await?;
    Ok(rows.into_iter().map(|row| row.track_id).collect())
}

/// Create the tag and put its first content in it. The content is read
/// before the tag exists, so a failure there leaves no empty tag behind.
pub(crate) async fn create(
    state: &AppState,
    name: String,
    with: Option<NewTagContent>,
) -> Result<(), AppError> {
    let name = tag_name(name)?;
    let track_ids = match with {
        Some(NewTagContent::Track(track_id)) => vec![track_id],
        Some(NewTagContent::Album(album_id)) => album_track_ids(state, &album_id).await?,
        None => Vec::new(),
    };

    let tag_id = state.library.catalog.create_tag(name).await?;

    if !track_ids.is_empty() {
        state
            .library
            .catalog
            .add_tag_to_tracks(&tag_id, &track_ids)
            .await?;
    }

    state.data_changed();
    Ok(())
}

pub(crate) async fn rename(state: &AppState, tag_id: TagId, name: String) -> Result<(), AppError> {
    let name = tag_name(name)?;
    ensure_tag_exists(state, &tag_id).await?;

    state.library.catalog.rename_tag(&tag_id, name).await?;
    state.data_changed();
    Ok(())
}

pub(crate) async fn delete(state: &AppState, tag_id: TagId) -> Result<(), AppError> {
    ensure_tag_exists(state, &tag_id).await?;

    state.library.catalog.delete_tag(&tag_id).await?;
    state.data_changed();
    Ok(())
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
        .add_tag_to_tracks(&tag_id, &track_ids)
        .await?;
    state.data_changed();
    Ok(())
}

/// Select these tags (the unknown ones dropped, and all the music when none is
/// known): the listing shown is the one
/// the new selection last showed, with its sort; the one shown now when it
/// has none, and the selection remembers it.
pub(crate) async fn set_filter(state: &AppState, tag_ids: Option<Vec<TagId>>) -> AppResult<()> {
    let known_tags: HashSet<_> = state
        .tags
        .current()
        .tags
        .into_iter()
        .map(|tag| tag.id)
        .collect();
    // A selection of tags that are all gone is all the music, not the songs
    // without a tag, which only an empty selection means.
    let valid_tag_ids = tag_ids.and_then(|tag_ids| {
        let asked = tag_ids.len();
        let known: Vec<_> = tag_ids
            .into_iter()
            .filter(|tag_id| known_tags.contains(tag_id))
            .collect();
        (asked == 0 || !known.is_empty()).then(|| sorted_tags(known))
    });

    let current = state
        .catalog_state
        .read(|catalog| catalog.library.shown.clone());
    let selection = crate::TagSelection::from_sorted_tags(valid_tag_ids.as_deref());
    let row = state.device.listing_view(&selection);
    let kind = row.kind.unwrap_or(current.kind());
    let shown = super::shown(&row, &valid_tag_ids, kind);
    state
        .device
        .update_settings(|settings| settings.set_listing_kind(selection, kind))
        .await?;
    state.update_catalog_state(|catalog| catalog.set_selected_tags(valid_tag_ids, shown));
    Ok(())
}

/// The tags, and the files of each and of the library.
pub(crate) async fn tags_view(library: &Library) -> AppResult<TagsViewModel> {
    let tags = tag_views(library, library.catalog.list_tags().await?).await?;
    let all = tape_core::TrackFilter::All;
    let library_files = library.catalog.collection_files(&all).await?;
    Ok(TagsViewModel {
        tags,
        selected_tags: None,
        local_only: false,
        library_files,
    })
}

/// `tags` as view models, in their order, with the files of each.
pub(crate) async fn tag_views(library: &Library, tags: Vec<Tag>) -> AppResult<Vec<TagViewModel>> {
    let local = library
        .local_files(
            tags.iter()
                .filter_map(|tag| tag.image.as_ref().map(|(blob, _)| blob)),
        )
        .await?;
    let ids: Vec<TagId> = tags.iter().map(|tag| tag.id.clone()).collect();
    let files = library.catalog.tag_files(&ids).await?;
    Ok(tags
        .into_iter()
        .map(|tag| TagViewModel {
            has_image: tag.image.is_some(),
            description: tag.description,
            image_path: tag.image.as_ref().and_then(|(blob, _)| {
                library.artwork_path_for_view(
                    Some(blob),
                    local.path(Some(blob)),
                    super::TAG_ARTWORK_EDGE_PX,
                )
            }),
            files: files.get(&tag.id).copied().unwrap_or_default(),
            id: tag.id,
            name: tag.display_name,
        })
        .collect())
}

/// Read the tags again, and those of the track shown, after the library's
/// data changed (`crate::projection`).
pub(crate) async fn refresh(state: &AppState) -> Result<(), AppError> {
    let fresh = tags_view(&state.library).await?;
    // A selection holding a deleted tag becomes the one without it, which
    // shows the listing that selection remembers.
    let deleted = state
        .catalog_state
        .read(|catalog| catalog.library.selected_tags.clone())
        .filter(|selected| {
            selected
                .iter()
                .any(|id| !fresh.tags.iter().any(|tag| tag.id == *id))
        });
    state.tags.update(|tags| {
        tags.tags = fresh.tags;
        tags.library_files = fresh.library_files;
    });
    if deleted.is_some() {
        set_filter(state, deleted).await?;
    }
    // A menu may be open on a track whose tags just changed.
    if let Some(track_id) = state.track_tags.current().track_id {
        load_track_tags(state, track_id).await?;
    }
    Ok(())
}

pub(crate) async fn load_track_tags(state: &AppState, track_id: TrackId) -> Result<(), AppError> {
    let tag_ids = state.library.catalog.track_tags(&track_id).await?;
    state.track_tags.publish(TrackTagsViewModel {
        track_id: Some(track_id),
        tag_ids,
    });
    Ok(())
}

async fn ensure_tag_exists(state: &AppState, tag_id: &TagId) -> Result<(), AppError> {
    let exists = state.library.catalog.tag(tag_id).await?.is_some();
    if exists {
        Ok(())
    } else {
        Err(AppError::Invalid(format!(
            "tag {} does not exist",
            tag_id.0
        )))
    }
}

fn tag_name(name: String) -> Result<String, AppError> {
    let name = name.trim().to_owned();
    if name.is_empty() {
        Err(AppError::Invalid("tag name cannot be empty".to_owned()))
    } else if name.chars().count() > MAX_TAG_NAME_CHARS {
        Err(AppError::Invalid(format!(
            "tag name exceeds {MAX_TAG_NAME_CHARS} characters"
        )))
    } else {
        Ok(name)
    }
}

/// Set or clear a tag's description or image; nothing is written when it
/// already has that value.
async fn edit_field(
    state: &AppState,
    tag_id: &TagId,
    field: TagField,
    value: Option<TagValue>,
) -> AppResult<()> {
    if state
        .library
        .catalog
        .edit_tag_field(tag_id, field, value)
        .await?
    {
        state.data_changed();
    }
    Ok(())
}

fn normalize_description(description: Option<String>) -> AppResult<Option<String>> {
    let text = description
        .unwrap_or_default()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    if text.chars().count() > 240 {
        return Err(AppError::Invalid(
            "Tag description exceeds 240 characters".into(),
        ));
    }
    Ok((!text.is_empty()).then_some(text))
}
