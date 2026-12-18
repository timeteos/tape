use tape_catalog::Tag;
use tape_core::ops::{Cover, MAX_TAG_NAME_CHARS, TagValue};
use tape_core::{TagId, TrackId};

use super::collections_track_ids;
use crate::state::app::AppState;
use crate::store::Library;
use crate::{
    AppError, AppResult, NewTagContent, Page, TagCommand, TagViewModel, TagsViewModel,
    TrackTagsViewModel,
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
            let value = TagValue::Description(normalize_description(description)?);
            if state.library.catalog.edit_tag_field(&tag_id, value).await? {
                state.data_changed();
            }
            Ok(())
        }
        TagCommand::SetImage { tag_id, image } => {
            let (blob, size) = match image {
                Some(path) => app.prepare_image(path).await?,
                None => app.generated_image().await?,
            };
            let value = TagValue::Image(Cover { blob, size });
            if state.library.catalog.edit_tag_field(&tag_id, value).await? {
                state.data_changed();
            }
            Ok(())
        }
        TagCommand::LoadTrackTags(track_id) => load_track_tags(state, track_id).await,
        TagCommand::ToggleTrackTag { track_id, tag_id } => {
            toggle_track_tag(state, track_id, tag_id).await
        }
        TagCommand::CreateTag { name, with } => create(app, state, name, with).await,
        TagCommand::RenameTag { tag_id, name } => rename(state, tag_id, name).await,
        TagCommand::DeleteTag { tag_id } => delete(state, tag_id).await,
        TagCommand::AddTracksToTag { tag_id, track_ids } => {
            add_tracks(state, tag_id, track_ids).await
        }
        TagCommand::RemoveTracksFromTag { tag_id, track_ids } => {
            remove_tracks(state, tag_id, track_ids).await
        }
        TagCommand::AddAlbumsToTag { tag_id, album_ids } => {
            let pages: Vec<_> = album_ids.into_iter().map(Page::Album).collect();
            let track_ids = collections_track_ids(state, &pages).await?;
            add_tracks(state, tag_id, track_ids).await
        }
        TagCommand::AddArtistsToTag { tag_id, artist_ids } => {
            let pages: Vec<_> = artist_ids.into_iter().map(Page::Artist).collect();
            let track_ids = collections_track_ids(state, &pages).await?;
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
            .remove_tag_from_tracks(&tag_id, std::slice::from_ref(&track_id))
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

/// Create the tag and put its first content in it. The content is read
/// before the tag exists, so a failure there leaves no empty tag behind.
pub(crate) async fn create(
    app: &crate::TapeApp,
    state: &AppState,
    name: String,
    with: Option<NewTagContent>,
) -> Result<(), AppError> {
    let name = tag_name(name)?;
    let track_ids = match with {
        Some(NewTagContent::Track(track_id)) => vec![track_id],
        Some(NewTagContent::Album(album_id)) => {
            collections_track_ids(state, &[Page::Album(album_id)]).await?
        }
        None => Vec::new(),
    };

    let (blob, size) = app.generated_image().await?;
    let tag_id = state
        .library
        .catalog
        .create_tag(name, Cover { blob, size })
        .await?;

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

pub(crate) async fn remove_tracks(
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
        .remove_tag_from_tracks(&tag_id, &track_ids)
        .await?;
    state.data_changed();
    Ok(())
}

/// The tags, and the files of each and of the library.
#[cfg(test)]
pub(crate) async fn tags_view(library: &Library) -> AppResult<TagsViewModel> {
    Ok(read_tags_view(library, library.catalog.list_tags().await?)
        .await?
        .0)
}

type TagSummaries = std::collections::HashMap<TagId, (usize, crate::ListingTotals)>;

async fn read_tags_view(
    library: &Library,
    tags: Vec<Tag>,
) -> AppResult<(TagsViewModel, TagSummaries)> {
    let (tags, summaries) = tag_views_with_summaries(library, tags).await?;
    let all = tape_core::TrackFilter::All;
    let library_files = library.catalog.collection_files(&all).await?;
    Ok((
        TagsViewModel {
            reported: None,
            tags,
            request: Default::default(),
            local_only: false,
            library_files,
            kept_files: None,
        },
        summaries,
    ))
}

/// `tags` as view models, in their order, with the files of each.
pub(crate) async fn tag_views(library: &Library, tags: Vec<Tag>) -> AppResult<Vec<TagViewModel>> {
    Ok(tag_views_with_summaries(library, tags).await?.0)
}

async fn tag_views_with_summaries(
    library: &Library,
    tags: Vec<Tag>,
) -> AppResult<(Vec<TagViewModel>, TagSummaries)> {
    let local = library
        .local_files(tags.iter().map(|tag| &tag.image.0))
        .await?;
    let ids: Vec<TagId> = tags.iter().map(|tag| tag.id.clone()).collect();
    let files = library.catalog.tag_files_with_duration(&ids).await?;
    let summaries: TagSummaries = files
        .iter()
        .map(|(id, (f, duration_seconds))| {
            (
                id.clone(),
                (
                    f.tracks as usize,
                    crate::ListingTotals {
                        duration_seconds: *duration_seconds,
                        downloaded_bytes: f.local_bytes,
                    },
                ),
            )
        })
        .collect();
    let mut artwork = library.artwork_lookup();
    let views = tags
        .into_iter()
        .map(|tag| TagViewModel {
            description: tag.description,
            artwork: artwork.get(Some(&tag.image.0), &local),
            files: files.get(&tag.id).map(|(f, _)| *f).unwrap_or_default(),
            id: tag.id,
            name: tag.display_name,
        })
        .collect();
    Ok((views, summaries))
}

/// Read the tags again, and those of the track shown, after the library's
/// data changed (`crate::projection`).
pub(crate) async fn refresh(state: &AppState) -> Result<(), AppError> {
    let tags = state.library.catalog.list_tags().await?;
    let images = tags
        .iter()
        .map(|tag| (tag.id.clone(), tag.image.0))
        .collect();
    let (fresh, summaries) = read_tags_view(&state.library, tags).await?;
    *state.tag_images.lock().unwrap_or_else(|e| e.into_inner()) = images;
    *state
        .tag_summaries
        .lock()
        .unwrap_or_else(|e| e.into_inner()) = summaries;
    state.tags.update(|tags| {
        tags.tags = fresh.tags;
        tags.library_files = fresh.library_files;
    });
    refresh_kept(state).await?;
    // Keep the remaining tags, or return to All Music if the last one was deleted.
    let request = state.read_catalog_state(|catalog| catalog.library.request());
    let settings = state.device.settings.current();
    let group = settings.all_music_group_by;
    if let Some(resolved) = state
        .tags
        .read(|tags| super::resolve_tags(&request, &tags.tags, group))
    {
        let shown = super::shown(&settings, resolved);
        state.update_catalog_state(|catalog| {
            if catalog.library.request() == request {
                let local_only = catalog.library.local_only;
                catalog.show(shown, local_only);
            }
        });
    }
    // A menu may be open on a track whose tags just changed.
    if let Some(track_id) = state.track_tags.current().track_id {
        load_track_tags(state, track_id).await?;
    }
    Ok(())
}

/// Update file counts and image paths using the last projected tags.
pub(crate) async fn refresh_files(state: &AppState) -> AppResult<()> {
    let ids = state.tags.read(|view| {
        view.tags
            .iter()
            .map(|tag| tag.id.clone())
            .collect::<Vec<_>>()
    });
    let images = state
        .tag_images
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clone();
    let library = &state.library;
    let local = library.local_files(images.values()).await?;
    let files = library.catalog.tag_files_with_duration(&ids).await?;
    let summaries: TagSummaries = files
        .iter()
        .map(|(id, (f, duration_seconds))| {
            (
                id.clone(),
                (
                    f.tracks as usize,
                    crate::ListingTotals {
                        duration_seconds: *duration_seconds,
                        downloaded_bytes: f.local_bytes,
                    },
                ),
            )
        })
        .collect();
    *state
        .tag_summaries
        .lock()
        .unwrap_or_else(|e| e.into_inner()) = summaries;
    let library_files = library
        .catalog
        .collection_files(&tape_core::TrackFilter::All)
        .await?;
    {
        let mut artwork = library.artwork_lookup();
        state.tags.update(|view| {
            view.library_files = library_files;
            for tag in &mut view.tags {
                tag.files = files.get(&tag.id).map(|(f, _)| *f).unwrap_or_default();
                let blob = images.get(&tag.id);
                tag.artwork = artwork.get(blob, &local);
            }
        });
    }
    refresh_kept(state).await
}

/// What automatic downloads keep, read again after the library or the
/// choices changed.
pub(crate) async fn refresh_kept(state: &AppState) -> AppResult<()> {
    let kept = match crate::files::auto_download::wanted_tracks(state) {
        Some(filter) => Some(state.library.catalog.collection_files(&filter).await?),
        None => None,
    };
    state.tags.update(|view| view.kept_files = kept);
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

pub(crate) fn normalize_description(description: Option<String>) -> AppResult<Option<String>> {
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
