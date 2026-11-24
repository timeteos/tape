use std::future::Future;
use std::sync::Mutex;

use tape_app::{
    AppCommand, AppView, CatalogCommand, CatalogRequest, CollectionKind, CommandView,
    DeviceSettingsChange, DownloadScope, FileCommand, GroupBy, NewTagContent, NotificationCommand,
    OnboardingCommand, Order, Page, PlaybackCommand, RequestType, StateView, TagCommand,
    TagSelection, TapeApp,
};
use tape_core::{AlbumSort, AlbumSortOrder, Placement, TagId, TrackId, TrackSort, TrackSortOrder};
use tape_player::Place;

use crate::dto::{
    AppStateDto, DownloadPlanDto, ListeningStatsDto, RemovalPlanDto, StatsPeriodDto, StorageDto,
};
use crate::observer::{ObserverHandle, SnapshotCallback};
use crate::{MobileBridgeError, MobileBridgeResult};

/// A scope from the UI: its kind (`track`, `file`, `album`, `artist`,
/// `tags` with a JSON list of tag ids, `library`) and the id of what it names (none for the library).
pub fn parse_scope(kind: &str, id: String) -> MobileBridgeResult<DownloadScope> {
    Ok(match kind {
        "track" => DownloadScope::Track(id.into()),
        "file" => DownloadScope::File(
            tape_core::BlobId::parse_text(&id)
                .map_err(|error| MobileBridgeError::new(error.to_string()))?,
        ),
        "album" => DownloadScope::Album(id.into()),
        "artist" => DownloadScope::Artist(id.into()),
        "tags" => DownloadScope::Tags(
            serde_json::from_str::<Vec<String>>(&id)
                .map_err(|error| MobileBridgeError::new(error.to_string()))?
                .into_iter()
                .map(TagId::from)
                .collect(),
        ),
        "library" => DownloadScope::Library,
        other => return Err(MobileBridgeError::new(format!("unknown scope: {other}"))),
    })
}

/// A collection kind named by the UI.
pub fn parse_collection_kind(kind: &str) -> MobileBridgeResult<CollectionKind> {
    Ok(match kind {
        "album" => CollectionKind::Album,
        "artist" => CollectionKind::Artist,
        "tag" => CollectionKind::Tag,
        other => {
            return Err(MobileBridgeError::new(format!(
                "unknown collection: {other}"
            )));
        }
    })
}

/// Waits for an app operation on the calling thread, which is never
/// one of the app's runtime (a native module's background thread).
fn wait<T>(read: impl Future<Output = T>) -> MobileBridgeResult<T> {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .build()
        .map_err(|error| {
            MobileBridgeError::new(format!("cannot wait for an app operation: {error}"))
        })?;
    Ok(runtime.block_on(read))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MobileLibraryGroupBy {
    Track,
    Album,
    Artist,
}

fn parse_track_sort(name: &str, ascending: bool) -> MobileBridgeResult<TrackSortOrder> {
    let key = match name {
        "tagOrder" => TrackSort::TagOrder,
        "artist" => TrackSort::Artist,
        "title" => TrackSort::Title,
        "album" => TrackSort::Album,
        "year" => TrackSort::Year,
        "duration" => TrackSort::Duration,
        other => {
            return Err(MobileBridgeError::new(format!(
                "unknown track sort: {other}"
            )));
        }
    };
    Ok(TrackSortOrder::new(key, ascending))
}

fn parse_album_sort(name: &str, ascending: bool) -> MobileBridgeResult<AlbumSortOrder> {
    let key = match name {
        "title" => AlbumSort::Title,
        "artist" => AlbumSort::Artist,
        "year" => AlbumSort::Year,
        other => {
            return Err(MobileBridgeError::new(format!(
                "unknown album sort: {other}"
            )));
        }
    };
    Ok(AlbumSortOrder::new(key, ascending))
}

fn playback_order(random: bool) -> Order {
    if random {
        Order::Random
    } else {
        Order::Canonic
    }
}

pub struct MobileBridge {
    shell: TapeApp,
    observer: Mutex<Option<ObserverHandle>>,
}

impl MobileBridge {
    pub fn new(shell: TapeApp) -> Self {
        Self {
            shell,
            observer: Mutex::new(None),
        }
    }

    pub fn request_notification_permission(&self) -> MobileBridgeResult<()> {
        self.dispatch_app(AppCommand::Notifications(
            NotificationCommand::RequestNotificationPermission,
        ))
    }
    pub fn refresh_notification_permission(&self) -> MobileBridgeResult<()> {
        self.dispatch_app(AppCommand::Notifications(
            NotificationCommand::RefreshNotificationPermission,
        ))
    }
    pub fn set_notification_preferences(
        &self,
        download_errors: Option<bool>,
        now_playing: Option<bool>,
    ) -> MobileBridgeResult<()> {
        self.dispatch_app(AppCommand::UpdateDeviceSettings(
            DeviceSettingsChange::Notifications {
                download_errors,
                now_playing,
            },
        ))
    }

    pub fn queue_source(&self, kind: String, id: String, next: bool) -> MobileBridgeResult<()> {
        let source = match kind.as_str() {
            "track" => tape_app::QueueSource::Track(id.into()),
            "album" => tape_app::QueueSource::Album(id.into()),
            "tag" => tape_app::QueueSource::Tag(id.into()),
            _ => {
                return Err(MobileBridgeError::new(
                    "queue source must be a track, album or tag",
                ));
            }
        };
        self.dispatch_app(AppCommand::Playback(if next {
            PlaybackCommand::PlayNext(source)
        } else {
            PlaybackCommand::AddToQueue(source)
        }))
    }

    pub fn confirm_tracklist_replacement(
        &self,
        request_id: String,
        replace: bool,
    ) -> MobileBridgeResult<()> {
        let request_id = request_id
            .parse::<u64>()
            .map_err(|e| MobileBridgeError::new(e.to_string()))?;
        self.dispatch_app(AppCommand::Playback(
            PlaybackCommand::ConfirmTracklistReplacement {
                request_id,
                replace,
            },
        ))
    }

    pub fn snapshot(&self) -> MobileBridgeResult<AppStateDto> {
        AppStateDto::try_from(self.shell.view_state())
    }

    /// Show a listing of the library, in the order the app remembers for it.
    /// Closes any page.
    pub fn set_library_group_by(&self, group_by: MobileLibraryGroupBy) -> MobileBridgeResult<()> {
        let group = match group_by {
            MobileLibraryGroupBy::Track => GroupBy::Track,
            MobileLibraryGroupBy::Album => GroupBy::Album,
            MobileLibraryGroupBy::Artist => GroupBy::Artist,
        };
        let app = self.app_command_view()?;
        let mut request = app.views.tags.view.request;
        request.request = RequestType::FullLibrary(group);
        app.commands
            .dispatch(AppCommand::Catalog(CatalogCommand::Show(request)))?;
        Ok(())
    }

    /// Sort the `group_by` listing (tracks or albums), which must be the one
    /// shown, by this attribute first, the previous order breaking ties.
    pub fn set_library_sort(
        &self,
        group_by: MobileLibraryGroupBy,
        attribute: &str,
        ascending: bool,
    ) -> MobileBridgeResult<()> {
        let app = self.app_command_view()?;
        let sort = match group_by {
            MobileLibraryGroupBy::Track => {
                let Some(listing) = app.views.catalog.view.listing() else {
                    return Ok(());
                };
                CatalogCommand::SetTrackSort {
                    view: listing.place.request.clone(),
                    first: parse_track_sort(attribute, ascending)?,
                }
            }
            MobileLibraryGroupBy::Album => {
                CatalogCommand::SetAlbumSort(parse_album_sort(attribute, ascending)?)
            }
            MobileLibraryGroupBy::Artist => {
                return Err(MobileBridgeError::new("artists have no sort"));
            }
        };
        app.commands.dispatch(AppCommand::Catalog(sort))?;
        Ok(())
    }

    /// Go back from an album or artist page to the listing.
    pub fn close_page(&self) -> MobileBridgeResult<()> {
        self.dispatch_app(AppCommand::Catalog(CatalogCommand::ClosePage))
    }

    /// Ask for other rows of the listing shown.
    pub fn set_library_visible_range(&self, start: u32, end: u32) -> MobileBridgeResult<()> {
        let StateView::App(app) = self.shell.view_state() else {
            return Ok(());
        };
        let Some(listing) = app
            .views
            .catalog
            .view
            .listing()
            .map(|listing| listing.place.clone())
        else {
            return Ok(());
        };
        self.dispatch_app(AppCommand::Catalog(CatalogCommand::SetRange {
            listing,
            range: start as usize..end as usize,
        }))
    }

    pub fn set_selected_tags(&self, tag_ids: Option<Vec<String>>) -> MobileBridgeResult<()> {
        let app = self.app_command_view()?;
        let request = match tag_ids {
            Some(ids) => RequestType::TagView(TagSelection::new(
                ids.into_iter().map(TagId::from).collect(),
            )),
            None => RequestType::FullLibrary(app.views.settings.view.all_music_group_by),
        };
        let request = CatalogRequest {
            request,
            local_only: app.views.tags.view.request.local_only,
        };
        app.commands
            .dispatch(AppCommand::Catalog(CatalogCommand::Show(request)))?;
        Ok(())
    }

    pub fn set_local_only(&self, local_only: bool) -> MobileBridgeResult<()> {
        let app = self.app_command_view()?;
        let mut request = app.views.tags.view.request;
        request.local_only = local_only;
        app.commands
            .dispatch(AppCommand::Catalog(CatalogCommand::Show(request)))?;
        Ok(())
    }

    /// Create a tag with its first content in one command: `content_kind`
    /// (`track` or `album`) and the id of what it names, both or neither.
    pub fn create_tag(
        &self,
        name: String,
        content_kind: Option<String>,
        content_id: Option<String>,
    ) -> MobileBridgeResult<()> {
        let with = match (content_kind.as_deref(), content_id) {
            (None, None) => None,
            (Some("track"), Some(id)) => Some(NewTagContent::Track(id.into())),
            (Some("album"), Some(id)) => Some(NewTagContent::Album(id.into())),
            (kind, id) => {
                return Err(MobileBridgeError::new(format!(
                    "invalid new tag content: kind {kind:?}, id {id:?}"
                )));
            }
        };
        self.dispatch_app(AppCommand::Tags(TagCommand::CreateTag { name, with }))
    }

    pub fn rename_tag(&self, tag_id: String, name: String) -> MobileBridgeResult<()> {
        self.dispatch_app(AppCommand::Tags(TagCommand::RenameTag {
            tag_id: tag_id.into(),
            name,
        }))
    }

    pub fn delete_tag(&self, tag_id: String) -> MobileBridgeResult<()> {
        self.dispatch_app(AppCommand::Tags(TagCommand::DeleteTag {
            tag_id: tag_id.into(),
        }))
    }

    pub fn set_tag_description(
        &self,
        tag_id: String,
        description: Option<String>,
    ) -> MobileBridgeResult<()> {
        self.dispatch_app(AppCommand::Tags(TagCommand::SetDescription {
            tag_id: tag_id.into(),
            description,
        }))
    }

    pub fn load_track_tags(&self, track_id: String) -> MobileBridgeResult<()> {
        self.dispatch_app(AppCommand::Tags(TagCommand::LoadTrackTags(track_id.into())))
    }

    pub fn toggle_track_tag(&self, track_id: String, tag_id: String) -> MobileBridgeResult<()> {
        self.dispatch_app(AppCommand::Tags(TagCommand::ToggleTrackTag {
            track_id: track_id.into(),
            tag_id: tag_id.into(),
        }))
    }

    pub fn add_album_to_tag(&self, tag_id: String, album_id: String) -> MobileBridgeResult<()> {
        self.dispatch_app(AppCommand::Tags(TagCommand::AddAlbumToTag {
            tag_id: tag_id.into(),
            album_id: album_id.into(),
        }))
    }

    pub fn add_tracks_to_tag(
        &self,
        tag_id: String,
        track_ids: Vec<String>,
    ) -> MobileBridgeResult<()> {
        self.dispatch_app(AppCommand::Tags(TagCommand::AddTracksToTag {
            tag_id: tag_id.into(),
            track_ids: track_ids.into_iter().map(TrackId::from).collect(),
        }))
    }

    pub fn move_tracks_in_tag(
        &self,
        tag_id: String,
        track_ids: Vec<String>,
        side: &str,
        anchor_track_id: String,
    ) -> MobileBridgeResult<()> {
        let placement = match side {
            "before" => Placement::Before(anchor_track_id.into()),
            "after" => Placement::After(anchor_track_id.into()),
            other => {
                return Err(MobileBridgeError::new(format!(
                    "unknown placement: {other}"
                )));
            }
        };
        self.dispatch_app(AppCommand::Tags(TagCommand::MoveTracks {
            tag_id: tag_id.into(),
            track_ids: track_ids.into_iter().map(TrackId::from).collect(),
            placement,
        }))
    }

    /// Search the library: the answer comes back in the snapshot's `search`,
    /// with the text it answers (the desktop palette's command).
    pub fn search(&self, text: impl Into<String>) -> MobileBridgeResult<()> {
        self.dispatch_app(AppCommand::Catalog(CatalogCommand::SearchPalette(
            text.into(),
        )))
    }

    /// Start publishing the Home view beside the current catalog listing.
    pub fn show_home(&self) -> MobileBridgeResult<()> {
        self.dispatch_app(AppCommand::ShowHome)
    }

    /// Stop publishing the Home view: it is dropped from the snapshot.
    pub fn hide_home(&self) -> MobileBridgeResult<()> {
        self.dispatch_app(AppCommand::HideHome)
    }

    /// Show an album's page in the catalog, as the desktop does from search.
    /// The tag selection is kept for when the library listing comes back.
    pub fn show_album(&self, album_id: impl Into<String>) -> MobileBridgeResult<()> {
        self.dispatch_app(AppCommand::Catalog(CatalogCommand::OpenAlbum(
            album_id.into().into(),
        )))
    }

    /// Show an artist's page in the catalog, as the desktop does from search.
    pub fn show_artist(&self, artist_id: impl Into<String>) -> MobileBridgeResult<()> {
        self.dispatch_app(AppCommand::Catalog(CatalogCommand::OpenArtist(
            artist_id.into().into(),
        )))
    }

    /// Onboarding: join a library shown on another device, with its code.
    /// The mobile app has no onboarding screens to show while the first sync
    /// goes on: they are finished first, and the library opens when that sync
    /// is done.
    pub fn join_library(&self, code: impl Into<String>) -> MobileBridgeResult<()> {
        self.dispatch_onboarding(OnboardingCommand::Finish)?;
        self.dispatch_onboarding(OnboardingCommand::JoinLibrary { code: code.into() })
    }

    pub fn leave_library(&self) -> MobileBridgeResult<()> {
        self.dispatch_app(AppCommand::LeaveLibrary)
    }

    /// A tapped track plays now, inserted right after the current one, as a
    /// desktop click does: the tracklist and the queue stay.
    pub fn play_track(&self, track_id: impl Into<String>) -> MobileBridgeResult<()> {
        self.dispatch_app(AppCommand::Playback(PlaybackCommand::PlayTrackNow(
            track_id.into().into(),
        )))
    }

    pub fn play_view(&self, random: bool) -> MobileBridgeResult<()> {
        self.dispatch_app(AppCommand::Playback(PlaybackCommand::Play(playback_order(
            random,
        ))))
    }

    pub fn play_collection(&self, kind: &str, id: String, random: bool) -> MobileBridgeResult<()> {
        let order = playback_order(random);
        let command = match parse_collection_kind(kind)? {
            CollectionKind::Album => PlaybackCommand::PlayCollection(Page::Album(id.into()), order),
            CollectionKind::Artist => {
                PlaybackCommand::PlayCollection(Page::Artist(id.into()), order)
            }
            CollectionKind::Tag => PlaybackCommand::PlayTag(id.into(), order),
        };
        self.dispatch_app(AppCommand::Playback(command))
    }

    /// Download what the scope lacks; refused when it does not fit (the UI
    /// asks `plan_download` first, to say so).
    pub fn download(&self, scope: DownloadScope) -> MobileBridgeResult<()> {
        self.dispatch_app(AppCommand::Files(FileCommand::Download(scope)))
    }

    pub fn set_auto_download_library(&self, keep: bool) -> MobileBridgeResult<()> {
        self.dispatch_app(AppCommand::Files(FileCommand::SetAutoDownloadLibrary {
            keep,
        }))
    }

    pub fn set_auto_download_tag(&self, tag_id: String, keep: bool) -> MobileBridgeResult<()> {
        self.dispatch_app(AppCommand::Files(FileCommand::SetAutoDownloadTag {
            tag: tag_id.into(),
            keep,
        }))
    }

    pub fn set_auto_download_margin(&self, bytes: u64) -> MobileBridgeResult<()> {
        self.dispatch_app(AppCommand::UpdateDeviceSettings(
            DeviceSettingsChange::SetAutoDownloadMargin(bytes),
        ))
    }

    pub fn cancel_downloads(&self, scope: DownloadScope) -> MobileBridgeResult<()> {
        self.dispatch_app(AppCommand::Files(FileCommand::CancelDownloads(scope)))
    }

    pub fn cancel_all_downloads(&self) -> MobileBridgeResult<()> {
        self.dispatch_app(AppCommand::Files(FileCommand::CancelAllDownloads))
    }

    /// The user saw the failures (the downloads' overview closed).
    pub fn clear_download_failures(&self) -> MobileBridgeResult<()> {
        self.dispatch_app(AppCommand::Files(FileCommand::ClearDownloadFailures))
    }

    /// Delete the scope's audio files from this device; the outcome is the
    /// downloads' message, or the status' last error.
    pub fn delete_files(&self, scope: DownloadScope) -> MobileBridgeResult<()> {
        self.dispatch_app(AppCommand::Files(FileCommand::DeleteFiles(scope)))
    }

    pub fn plan_download(&self, scope: DownloadScope) -> MobileBridgeResult<DownloadPlanDto> {
        Ok(wait(self.shell.plan_download(scope))??.into())
    }

    pub fn plan_removal(&self, scope: DownloadScope) -> MobileBridgeResult<RemovalPlanDto> {
        Ok(wait(self.shell.plan_removal(scope))??.into())
    }

    pub fn storage(&self, kind: CollectionKind) -> MobileBridgeResult<StorageDto> {
        Ok(wait(self.shell.storage(kind))??.into())
    }

    pub fn listening_stats(
        &self,
        period: StatsPeriodDto,
        back: u32,
    ) -> MobileBridgeResult<ListeningStatsDto> {
        Ok(wait(self.shell.listening_stats(period.into(), back))??.into())
    }

    pub fn next_track(&self) -> MobileBridgeResult<()> {
        self.dispatch_app(AppCommand::Playback(PlaybackCommand::Skip))
    }
    pub fn previous_track(&self) -> MobileBridgeResult<()> {
        self.dispatch_app(AppCommand::Playback(PlaybackCommand::Previous))
    }

    pub fn toggle_playback(&self) -> MobileBridgeResult<()> {
        self.dispatch_app(AppCommand::Playback(PlaybackCommand::TogglePlayback))
    }

    pub fn seek_playback(&self, position_ms: u64) -> MobileBridgeResult<()> {
        self.dispatch_app(AppCommand::Playback(PlaybackCommand::Seek(position_ms)))
    }

    pub fn read_tracklist_page(
        &self,
        tape_start: Option<usize>,
        added_start: usize,
    ) -> MobileBridgeResult<()> {
        self.dispatch_app(AppCommand::Playback(PlaybackCommand::ReadTracklistPage {
            tape_start,
            added_start,
        }))
    }

    pub fn activate_tracklist_entry(&self, place: Place) -> MobileBridgeResult<()> {
        self.dispatch_app(AppCommand::Playback(match place {
            Place::Tape(index) => PlaybackCommand::ActivateTracklistEntry(index),
            Place::Added(index) => PlaybackCommand::ActivateQueuedEntry(index),
        }))
    }

    pub fn swap_tracklist_places(&self, first: Place, second: Place) -> MobileBridgeResult<()> {
        self.dispatch_app(AppCommand::Playback(PlaybackCommand::SwapTracklistPlaces(
            first, second,
        )))
    }

    pub fn remove_queued_entry(&self, index: usize) -> MobileBridgeResult<()> {
        self.dispatch_app(AppCommand::Playback(PlaybackCommand::RemoveQueuedEntry(
            index,
        )))
    }

    pub fn clear_queue(&self) -> MobileBridgeResult<()> {
        self.dispatch_app(AppCommand::Playback(PlaybackCommand::ClearQueue))
    }

    pub fn clear_tracklist(&self) -> MobileBridgeResult<()> {
        self.dispatch_app(AppCommand::Playback(PlaybackCommand::ClearTracklist))
    }

    /// Push the state to `callback` as it changes (see `crate::observer`):
    /// the whole state first.
    pub fn start_observing(&self, callback: SnapshotCallback) {
        self.stop_observing();
        let handle = crate::observer::start(self.shell.clone(), callback);
        *self.observer.lock().unwrap_or_else(|e| e.into_inner()) = Some(handle);
    }

    pub fn stop_observing(&self) {
        let mut slot = self.observer.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(handle) = slot.take() {
            handle.stop();
        }
    }

    fn dispatch_app(&self, command: AppCommand) -> MobileBridgeResult<()> {
        self.app_command_view()?.commands.dispatch(command)?;
        Ok(())
    }

    fn dispatch_onboarding(&self, command: OnboardingCommand) -> MobileBridgeResult<()> {
        match self.shell.view_state() {
            StateView::Onboarding(onboarding) => {
                onboarding.commands.dispatch(command)?;
                Ok(())
            }
            _ => Err(crate::MobileBridgeError::new(
                "setup commands are not available in the active mode",
            )),
        }
    }

    fn app_command_view(&self) -> MobileBridgeResult<CommandView<AppCommand, AppView>> {
        match self.shell.view_state() {
            StateView::App(app) => Ok(app),
            _ => Err(crate::MobileBridgeError::new(
                "app commands are not available in the active mode",
            )),
        }
    }
}

#[cfg(test)]
mod tests;
