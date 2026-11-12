use std::collections::HashSet;
use std::future::Future;
use std::sync::Mutex;

use tape_app::{
    AlbumSortAttribute, AppCommand, AppView, CatalogFilter, CatalogGroupSort, CatalogQuery,
    CatalogViewModel, CollectionKind, CommandView, DEFAULT_TRACK_SORT, DownloadScope, SetupCommand,
    StateView, TagsViewModel, TapeApp,
};
use tape_core::TagId;

use crate::dto::{AppStateDto, DownloadPlanDto, RemovalPlanDto, StorageDto};
use crate::observer::{ObserverHandle, SnapshotCallback};
use crate::{MobileBridgeError, MobileBridgeResult};

/// A scope from the UI: its kind (`track`, `file`, `album`, `artist`,
/// `tag`, `library`) and the id of what it names (none for the library).
pub fn parse_scope(kind: &str, id: String) -> MobileBridgeResult<DownloadScope> {
    Ok(match kind {
        "track" => DownloadScope::Track(id.into()),
        "file" => DownloadScope::File(
            tape_core::BlobId::parse_text(&id)
                .map_err(|error| MobileBridgeError::new(error.to_string()))?,
        ),
        "album" => DownloadScope::Album(id.into()),
        "artist" => DownloadScope::Artist(id.into()),
        "tag" => DownloadScope::Tag(id.into()),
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
        self.dispatch_app(AppCommand::RequestNotificationPermission)
    }
    pub fn refresh_notification_permission(&self) -> MobileBridgeResult<()> {
        self.dispatch_app(AppCommand::RefreshNotificationPermission)
    }
    pub fn set_notification_preferences(
        &self,
        download_errors: Option<bool>,
        now_playing: Option<bool>,
    ) -> MobileBridgeResult<()> {
        self.dispatch_app(AppCommand::SetNotificationPreferences {
            download_errors,
            now_playing,
        })
    }

    pub fn snapshot(&self) -> MobileBridgeResult<AppStateDto> {
        AppStateDto::try_from(self.shell.view_state())
    }

    pub fn set_library_group_by(&self, group_by: MobileLibraryGroupBy) -> MobileBridgeResult<()> {
        let app = self.app_command_view()?;
        let filter = tag_filter(&app.views.tags.view);
        let group_and_sort_by = match group_by {
            MobileLibraryGroupBy::Track => CatalogGroupSort::Track(current_track_sort(&app.views)),
            MobileLibraryGroupBy::Album => CatalogGroupSort::Album(current_album_sort(&app.views)),
            MobileLibraryGroupBy::Artist => CatalogGroupSort::Artist,
        };

        self.dispatch_app(AppCommand::SetCatalogQuery(CatalogQuery {
            group_and_sort_by,
            filter,
            requested_range: 0..200,
        }))
    }

    pub fn set_library_track_visible_range(&self, start: u32, end: u32) -> MobileBridgeResult<()> {
        let app = self.app_command_view()?;
        self.dispatch_app(AppCommand::SetCatalogQuery(CatalogQuery {
            group_and_sort_by: catalog_group(&app.views),
            filter: tag_filter(&app.views.tags.view),
            requested_range: start as usize..end as usize,
        }))
    }

    pub fn set_selected_tags(&self, tag_ids: Option<Vec<String>>) -> MobileBridgeResult<()> {
        let tag_ids = tag_ids.map(|ids| ids.into_iter().map(TagId::from).collect());
        self.dispatch_app(AppCommand::SetTagFilter { tag_ids })
    }

    /// Search the library: the answer comes back in the snapshot's `search`,
    /// with the text it answers (the desktop palette's command).
    pub fn search(&self, text: impl Into<String>) -> MobileBridgeResult<()> {
        self.dispatch_app(AppCommand::SearchPalette(text.into()))
    }

    /// Show an album's page in the catalog, as the desktop does from search.
    /// The tag selection is kept for when the library listing comes back.
    pub fn show_album(&self, album_id: impl Into<String>) -> MobileBridgeResult<()> {
        let app = self.app_command_view()?;
        self.dispatch_app(AppCommand::SetCatalogQuery(CatalogQuery {
            group_and_sort_by: catalog_group(&app.views),
            filter: CatalogFilter::Album(album_id.into().into()),
            // Detail pages render the complete collection, rather than a listing window.
            requested_range: 0..usize::MAX,
        }))
    }

    /// Show an artist's page in the catalog, as the desktop does from search.
    pub fn show_artist(&self, artist_id: impl Into<String>) -> MobileBridgeResult<()> {
        self.dispatch_app(AppCommand::SetCatalogQuery(CatalogQuery {
            group_and_sort_by: CatalogGroupSort::Artist,
            filter: CatalogFilter::Artist(artist_id.into().into()),
            // Detail pages render the complete collection, rather than a listing window.
            requested_range: 0..usize::MAX,
        }))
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
        self.dispatch_app(AppCommand::InviteDevice)
    }

    pub fn cancel_invitation(&self) -> MobileBridgeResult<()> {
        self.dispatch_app(AppCommand::CancelInvitation)
    }

    pub fn remove_device(&self, device_id: impl Into<String>) -> MobileBridgeResult<()> {
        self.dispatch_app(AppCommand::RemoveDevice {
            device_id: device_id.into(),
        })
    }

    pub fn play_track(&self, track_id: impl Into<String>) -> MobileBridgeResult<()> {
        self.dispatch_app(AppCommand::PlayTrack(track_id.into().into()))
    }

    pub fn activate_track_from_view(
        &self,
        track_id: impl Into<String>,
        shuffling: bool,
    ) -> MobileBridgeResult<()> {
        let track = track_id.into().into();
        self.dispatch_app(if shuffling {
            AppCommand::PlayTrackShuffled(track)
        } else {
            AppCommand::PlayTrack(track)
        })
    }

    /// Download what the scope lacks; refused when it does not fit (the UI
    /// asks `plan_download` first, to say so).
    pub fn download(&self, scope: DownloadScope) -> MobileBridgeResult<()> {
        self.dispatch_app(AppCommand::Download(scope))
    }

    pub fn cancel_downloads(&self, scope: DownloadScope) -> MobileBridgeResult<()> {
        self.dispatch_app(AppCommand::CancelDownloads(scope))
    }

    pub fn cancel_all_downloads(&self) -> MobileBridgeResult<()> {
        self.dispatch_app(AppCommand::CancelAllDownloads)
    }

    /// The user saw the failures (the downloads' overview closed).
    pub fn clear_download_failures(&self) -> MobileBridgeResult<()> {
        self.dispatch_app(AppCommand::ClearDownloadFailures)
    }

    /// Delete the scope's audio files from this device; the outcome is the
    /// downloads' message, or the status' last error.
    pub fn delete_files(&self, scope: DownloadScope) -> MobileBridgeResult<()> {
        self.dispatch_app(AppCommand::DeleteFiles(scope))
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
        self.dispatch_app(AppCommand::Skip)
    }
    pub fn previous_track(&self) -> MobileBridgeResult<()> {
        self.dispatch_app(AppCommand::Previous)
    }

    pub fn toggle_playback(&self) -> MobileBridgeResult<()> {
        self.dispatch_app(AppCommand::TogglePlayback)
    }

    pub fn seek_playback(&self, position_ms: u64) -> MobileBridgeResult<()> {
        self.dispatch_app(AppCommand::Seek(position_ms))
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

fn catalog_group(app: &AppView) -> CatalogGroupSort {
    match &app.catalog.view {
        CatalogViewModel::Tracks(view) => CatalogGroupSort::Track(view.sort),
        CatalogViewModel::Albums(view) => CatalogGroupSort::Album(view.sort),
        CatalogViewModel::Album(_) => CatalogGroupSort::Album(default_album_sort()),
        CatalogViewModel::Artists(_) | CatalogViewModel::Artist(_) => CatalogGroupSort::Artist,
    }
}

fn current_track_sort(app: &AppView) -> tape_app::TrackSortSpec {
    match &app.catalog.view {
        CatalogViewModel::Tracks(view) => view.sort,
        _ => DEFAULT_TRACK_SORT,
    }
}

fn current_album_sort(app: &AppView) -> [AlbumSortAttribute; 2] {
    match &app.catalog.view {
        CatalogViewModel::Albums(view) => view.sort,
        _ => default_album_sort(),
    }
}

fn default_album_sort() -> [AlbumSortAttribute; 2] {
    [Default::default(), Default::default()]
}

fn tag_filter(tags: &TagsViewModel) -> CatalogFilter {
    CatalogFilter::Tags(
        tags.selected_tags
            .as_ref()
            .map(|tags| tags.iter().cloned().collect::<HashSet<_>>()),
    )
}

#[cfg(test)]
mod tests;
