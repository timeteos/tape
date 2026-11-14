use std::future::Future;
use std::sync::Mutex;

use tape_app::{
    AlbumSortAttribute, AlbumSortSpec, AppCommand, AppView, CatalogCommand, CatalogViewModel,
    CollectionKind, CommandView, DEFAULT_ALBUM_SORT, DEFAULT_TRACK_SORT, DeviceCommand,
    DownloadScope, FileCommand, NotificationCommand, Order, PlaybackCommand, SetupCommand,
    SortOrder, StateView, TapeApp, TrackSortAttribute, TrackSortSpec, prepend_track_sort,
};
use tape_core::TagId;

use crate::dto::{AppStateDto, DownloadPlanDto, RemovalPlanDto, StorageDto};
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

/// How the storage screen groups what is on this device.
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

/// Waits for one of the app's reads on the calling thread, which is never
/// one of the app's runtime (a native module's background thread).
fn wait<T>(read: impl Future<Output = T>) -> MobileBridgeResult<T> {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .build()
        .map_err(|error| MobileBridgeError::new(format!("cannot wait for a read: {error}")))?;
    Ok(runtime.block_on(read))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MobileLibraryGroupBy {
    Track,
    Album,
    Artist,
}

fn parse_track_sort(name: &str, order: SortOrder) -> MobileBridgeResult<TrackSortAttribute> {
    Ok(match name {
        "artist" => TrackSortAttribute::Artist(order),
        "title" => TrackSortAttribute::Title(order),
        "album" => TrackSortAttribute::Album(order),
        "year" => TrackSortAttribute::Year(order),
        "duration" => TrackSortAttribute::Duration(order),
        other => {
            return Err(MobileBridgeError::new(format!(
                "unknown track sort: {other}"
            )));
        }
    })
}

fn parse_album_sort(name: &str, order: SortOrder) -> MobileBridgeResult<AlbumSortAttribute> {
    Ok(match name {
        "title" => AlbumSortAttribute::Title(order),
        "artist" => AlbumSortAttribute::Artist(order),
        "year" => AlbumSortAttribute::Year(order),
        other => {
            return Err(MobileBridgeError::new(format!(
                "unknown album sort: {other}"
            )));
        }
    })
}

/// The rows of the track listing asked for when it is shown; the UI asks for
/// others as it scrolls.
const FIRST_TRACK_ROWS: std::ops::Range<usize> = 0..200;

fn show_tracks(sort: TrackSortSpec) -> CatalogCommand {
    CatalogCommand::ShowTracks {
        sort,
        range: FIRST_TRACK_ROWS,
    }
}

fn show_albums(sort: AlbumSortSpec) -> CatalogCommand {
    CatalogCommand::ShowAlbums { sort }
}

/// The track sort of the listing when it is the one shown, else the default.
fn track_sort_shown(shown: &CatalogViewModel) -> TrackSortSpec {
    match shown {
        CatalogViewModel::Tracks(view) => view.sort,
        _ => DEFAULT_TRACK_SORT,
    }
}

fn album_sort_shown(shown: &CatalogViewModel) -> AlbumSortSpec {
    match shown {
        CatalogViewModel::Albums(view) => view.sort,
        _ => DEFAULT_ALBUM_SORT,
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
        self.dispatch_app(AppCommand::Notifications(
            NotificationCommand::SetNotificationPreferences {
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

    /// Show a listing of the library, in the order it has (the default if
    /// another is shown). Closes any page.
    pub fn set_library_group_by(&self, group_by: MobileLibraryGroupBy) -> MobileBridgeResult<()> {
        let app = self.app_command_view()?;
        let shown = &app.views.catalog.view;
        self.dispatch_app(AppCommand::Catalog(match group_by {
            MobileLibraryGroupBy::Track => show_tracks(track_sort_shown(shown)),
            MobileLibraryGroupBy::Album => show_albums(album_sort_shown(shown)),
            MobileLibraryGroupBy::Artist => CatalogCommand::ShowArtists,
        }))
    }

    /// Sort the `group_by` listing (tracks or albums) by this attribute
    /// first, the previous order breaking ties, as on the desktop. The
    /// previous order is that of the listing when it is the one shown, the
    /// default otherwise.
    pub fn set_library_sort(
        &self,
        group_by: MobileLibraryGroupBy,
        attribute: &str,
        ascending: bool,
    ) -> MobileBridgeResult<()> {
        let app = self.app_command_view()?;
        let shown = &app.views.catalog.view;
        let order = if ascending {
            SortOrder::Up
        } else {
            SortOrder::Down
        };
        self.dispatch_app(AppCommand::Catalog(match group_by {
            MobileLibraryGroupBy::Track => show_tracks(prepend_track_sort(
                parse_track_sort(attribute, order)?,
                track_sort_shown(shown),
            )),
            MobileLibraryGroupBy::Album => show_albums([
                parse_album_sort(attribute, order)?,
                album_sort_shown(shown)[0],
            ]),
            MobileLibraryGroupBy::Artist => {
                return Err(MobileBridgeError::new("artists have no sort"));
            }
        }))
    }

    /// Go back from an album or artist page to the listing.
    pub fn close_page(&self) -> MobileBridgeResult<()> {
        self.dispatch_app(AppCommand::Catalog(CatalogCommand::ClosePage))
    }

    pub fn set_library_track_visible_range(&self, start: u32, end: u32) -> MobileBridgeResult<()> {
        self.dispatch_app(AppCommand::Catalog(CatalogCommand::SetTrackRange(
            start as usize..end as usize,
        )))
    }

    pub fn set_selected_tags(&self, tag_ids: Option<Vec<String>>) -> MobileBridgeResult<()> {
        let tag_ids = tag_ids.map(|ids| ids.into_iter().map(TagId::from).collect());
        self.dispatch_app(AppCommand::Catalog(CatalogCommand::SetTagFilter {
            tag_ids,
        }))
    }

    /// Search the library: the answer comes back in the snapshot's `search`,
    /// with the text it answers (the desktop palette's command).
    pub fn search(&self, text: impl Into<String>) -> MobileBridgeResult<()> {
        self.dispatch_app(AppCommand::Catalog(CatalogCommand::SearchPalette(
            text.into(),
        )))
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

    /// Setup: create a new library on this device.
    pub fn create_library(&self, name: impl Into<String>) -> MobileBridgeResult<()> {
        self.dispatch_setup(SetupCommand::CreateLibrary { name: name.into() })
    }

    /// Setup: join a library shown on another device, with its code.
    pub fn join_library(&self, code: impl Into<String>) -> MobileBridgeResult<()> {
        self.dispatch_setup(SetupCommand::JoinLibrary { code: code.into() })
    }

    /// Show a pairing code (in the library info) to add a device.
    pub fn invite_device(&self) -> MobileBridgeResult<()> {
        self.dispatch_app(AppCommand::Devices(DeviceCommand::InviteDevice))
    }

    pub fn cancel_invitation(&self) -> MobileBridgeResult<()> {
        self.dispatch_app(AppCommand::Devices(DeviceCommand::CancelInvitation))
    }

    pub fn remove_device(&self, device_id: impl Into<String>) -> MobileBridgeResult<()> {
        self.dispatch_app(AppCommand::Devices(DeviceCommand::RemoveDevice {
            device_id: device_id.into(),
        }))
    }

    pub fn play_track(&self, track_id: impl Into<String>) -> MobileBridgeResult<()> {
        self.dispatch_app(AppCommand::Playback(PlaybackCommand::Play(
            Order::StartingAt(track_id.into().into()),
        )))
    }

    pub fn play_view(&self, random: bool) -> MobileBridgeResult<()> {
        let order = if random {
            Order::Random
        } else {
            Order::Canonic
        };
        self.dispatch_app(AppCommand::Playback(PlaybackCommand::Play(order)))
    }

    /// Download what the scope lacks; refused when it does not fit (the UI
    /// asks `plan_download` first, to say so).
    pub fn download(&self, scope: DownloadScope) -> MobileBridgeResult<()> {
        self.dispatch_app(AppCommand::Files(FileCommand::Download(scope)))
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

    fn dispatch_setup(&self, command: SetupCommand) -> MobileBridgeResult<()> {
        match self.shell.view_state() {
            StateView::Setup(setup) => {
                setup.commands.dispatch(command)?;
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
