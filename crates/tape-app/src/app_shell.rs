use std::path::{Path, PathBuf};
use std::sync::Arc;

use tape_catalog::{Catalog, CatalogConfig};
use tape_core::tracklist::TrackListPosition;
use tape_core::{AlbumId, ArtistId, DeviceId, NodeId, TagId, TrackId};
use tape_playback::PlaybackEvent;
use tokio::runtime::{Builder, Runtime};
use tokio::sync::{broadcast, mpsc, watch};

use crate::PeerId;
use crate::components::{AppStorage, PlaybackService, RustBlobTransferService};
use crate::connection::ConnectionService;
use crate::controller::AppController;
use crate::sync::RustSyncEngine;
use crate::{
    AlbumSortAttribute, AppError, AppViewModel, LibraryData, LibraryErrorViewModel, LibraryGroupBy,
    LibraryInfoViewModel, LibraryViewModel, PlayerViewModel, ReplicationViewModel,
    SearchBarViewModel, StatusViewModel, TagsViewModel, TrackSortAttribute, TracklistViewModel,
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppShellConfig {
    pub device_id: DeviceId,
    pub device_name: String,
    pub db_path: PathBuf,
    pub library_name: String,
    pub files_path: PathBuf,
}

impl AppShellConfig {
    pub fn new(device_id: impl Into<DeviceId>, db_path: impl Into<PathBuf>) -> Self {
        let db_path = db_path.into();
        let files_path = default_files_path_for_db(&db_path);
        Self {
            device_id: device_id.into(),
            device_name: default_device_name(),
            db_path,
            library_name: "Tape Library".to_owned(),
            files_path,
        }
    }
}

pub struct AppShellServices {
    pub playback: Arc<dyn PlaybackService>,
    pub storage: Arc<dyn AppStorage>,
    pub connection: Arc<dyn ConnectionService>,
}

impl AppShellServices {
    pub fn new(
        playback: Arc<dyn PlaybackService>,
        storage: Arc<dyn AppStorage>,
        connection: Arc<dyn ConnectionService>,
    ) -> Self {
        Self {
            playback,
            storage,
            connection,
        }
    }
}

#[derive(Clone)]
pub struct AppShell {
    pub(crate) inner: Arc<AppShellInner>,
}

pub(crate) struct AppShellInner {
    pub(crate) config: AppShellConfig,
    pub(crate) _runtime: Runtime,
    pub(crate) commands: mpsc::UnboundedSender<AppCommand>,
    pub(crate) player_view: watch::Receiver<Option<PlayerViewModel>>,
    pub(crate) library_view: watch::Receiver<LibraryViewModel>,
    pub(crate) tracklist_view: watch::Receiver<TracklistViewModel>,
    pub(crate) search_view: watch::Receiver<SearchBarViewModel>,
    pub(crate) tags_view: watch::Receiver<TagsViewModel>,
    pub(crate) status_view: watch::Receiver<StatusViewModel>,
    pub(crate) replication_view: watch::Receiver<ReplicationViewModel>,
    pub(crate) library_info_view: watch::Receiver<LibraryInfoViewModel>,
}

#[derive(Debug)]
pub(crate) enum AppCommand {
    SetSearchQuery(String),
    SetGroupBy(LibraryGroupBy),
    SetLibraryTrackVisibleRange {
        start: usize,
        end: usize,
    },
    ToggleSort(TrackSortAttribute),
    ToggleAlbumSort(AlbumSortAttribute),
    ViewAlbum(AlbumId),
    BackFromAlbum,
    ViewArtist(ArtistId),
    BackFromArtist,
    SelectTrack(TrackId),
    ActivateTrackFromView {
        track_id: TrackId,
        shuffling: bool,
    },
    ActivateTracklistEntry(TrackListPosition),
    PlayTrack(TrackId),
    TogglePlayback,
    SnapTracklistToCurrent,
    ClearTracklist,
    Previous,
    Seek(u64),
    Skip,
    RestartCurrentTrack,
    ImportPath(std::path::PathBuf),
    RefreshLibrary,
    StartLibraryDiscovery,
    StopLibraryDiscovery,
    SubmitPairingCode(String),
    StartPairingServer,
    CancelPairingServer,
    SyncLibrary(PeerId),
    SyncAllLibraries,
    DownloadTrackFromMainNode {
        track_id: TrackId,
    },
    DownloadTracksFromMainNode {
        track_ids: Vec<TrackId>,
    },
    DownloadTrack {
        track_id: TrackId,
        peer_id: PeerId,
    },
    DownloadTracks {
        track_ids: Vec<TrackId>,
        peer_id: PeerId,
    },
    DownloadTracksWithTag {
        tag_id: TagId,
        peer_id: PeerId,
    },
    ToggleTrackTag {
        track_id: TrackId,
        tag_id: TagId,
    },
    CreateTag {
        name: String,
        track_id: Option<TrackId>,
    },
    SetSelectedTags(Option<std::collections::HashSet<TagId>>),
    RefreshPeerStatus(PeerId),
    RefreshAllPeerStatuses,
}

impl AppShell {
    pub fn open(
        config: AppShellConfig,
        build_services: impl FnOnce(Arc<Catalog>) -> Result<AppShellServices, AppError>,
    ) -> Result<Self, AppError> {
        let runtime = Builder::new_multi_thread()
            .enable_all()
            .build()
            .map_err(|error| AppError::new(format!("failed to build tokio runtime: {error}")))?;

        let catalog = match runtime.block_on(Catalog::open(CatalogConfig {
            db_path: config.db_path.clone(),
            device_id: config.device_id.clone(),
            node_id: NodeId::from(config.device_id.0.clone()),
            device_name: config.device_name.clone(),
            library_name: config.library_name.clone(),
        })) {
            Ok(catalog) => Arc::new(catalog),
            Err(error) => return Ok(Self::unavailable(config, runtime, error.to_string())),
        };
        let AppShellServices {
            playback,
            storage,
            connection,
        } = build_services(catalog.clone())?;
        let replication = connection.replication_manager();
        let sync_engine = Arc::new(RustSyncEngine::new(catalog.clone(), connection.clone()));
        let blob_transfer = Arc::new(RustBlobTransferService::new(
            catalog.clone(),
            replication.clone(),
            storage.clone(),
        ));
        let playback_events: broadcast::Receiver<PlaybackEvent> = playback.subscribe();

        let (commands, command_rx) = mpsc::unbounded_channel();
        let (player_view_tx, player_view_rx) = watch::channel(None);
        let (library_view_tx, library_view_rx) = watch::channel(LibraryViewModel::default());
        let (tracklist_view_tx, tracklist_view_rx) = watch::channel(TracklistViewModel::default());
        let (search_view_tx, search_view_rx) = watch::channel(SearchBarViewModel::default());
        let (tags_view_tx, tags_view_rx) = watch::channel(TagsViewModel::default());
        let (status_view_tx, status_view_rx) = watch::channel(StatusViewModel::default());
        let (replication_view_tx, replication_view_rx) =
            watch::channel(ReplicationViewModel::default());
        let (library_info_view_tx, library_info_view_rx) =
            watch::channel(LibraryInfoViewModel::default());

        let controller = match runtime.block_on(AppController::bootstrap(
            catalog.clone(),
            playback.clone(),
            blob_transfer,
            connection,
            sync_engine,
            replication.clone(),
            storage,
            playback_events,
            command_rx,
            player_view_tx,
            library_view_tx,
            tracklist_view_tx,
            search_view_tx,
            tags_view_tx,
            status_view_tx,
            replication_view_tx,
            library_info_view_tx,
            config.library_name.clone(),
        )) {
            Ok(controller) => controller,
            Err(error) => return Ok(Self::unavailable(config, runtime, error.message)),
        };

        runtime.spawn(async move {
            controller.run().await;
        });

        Ok(Self {
            inner: Arc::new(AppShellInner {
                config,
                _runtime: runtime,
                commands,
                player_view: player_view_rx,
                library_view: library_view_rx,
                tracklist_view: tracklist_view_rx,
                search_view: search_view_rx,
                tags_view: tags_view_rx,
                status_view: status_view_rx,
                replication_view: replication_view_rx,
                library_info_view: library_info_view_rx,
            }),
        })
    }

    fn unavailable(config: AppShellConfig, runtime: Runtime, message: String) -> Self {
        let (commands, _command_rx) = mpsc::unbounded_channel();
        let (_, player_view_rx) = watch::channel(None);
        let (_, library_view_rx) = watch::channel(LibraryViewModel {
            data: LibraryData::Error(LibraryErrorViewModel {
                title: "Catalog unavailable".to_owned(),
                message: format!("{}\n\nDatabase: {}", message, config.db_path.display()),
            }),
            ..LibraryViewModel::default()
        });
        let (_, tracklist_view_rx) = watch::channel(TracklistViewModel::default());
        let (_, search_view_rx) = watch::channel(SearchBarViewModel::default());
        let (_, tags_view_rx) = watch::channel(TagsViewModel::default());
        let (_, status_view_rx) = watch::channel(StatusViewModel::default());
        let (_, replication_view_rx) = watch::channel(ReplicationViewModel::default());
        let (_, library_info_view_rx) = watch::channel(LibraryInfoViewModel {
            library_name: config.library_name.clone(),
            database_path: config.db_path.clone(),
            files_path: config.files_path.clone(),
            ..LibraryInfoViewModel::default()
        });

        Self {
            inner: Arc::new(AppShellInner {
                config,
                _runtime: runtime,
                commands,
                player_view: player_view_rx,
                library_view: library_view_rx,
                tracklist_view: tracklist_view_rx,
                search_view: search_view_rx,
                tags_view: tags_view_rx,
                status_view: status_view_rx,
                replication_view: replication_view_rx,
                library_info_view: library_info_view_rx,
            }),
        }
    }

    pub fn summary(&self) -> &'static str {
        "single-process shell embedding UI, player, catalog node and replication"
    }

    pub fn device_id(&self) -> &DeviceId {
        &self.inner.config.device_id
    }

    pub fn db_path(&self) -> &Path {
        &self.inner.config.db_path
    }

    pub fn files_path(&self) -> &Path {
        &self.inner.config.files_path
    }

    pub fn view(&self) -> AppViewModel {
        AppViewModel {
            player: self.player_view(),
            library: self.library_view(),
            tracklist: self.tracklist_view(),
            search: self.search_view(),
            tags: self.tags_view(),
            status: self.status_view(),
            replication: self.replication_view(),
            library_info: self.library_info_view(),
        }
    }

    pub fn player_view(&self) -> Option<PlayerViewModel> {
        self.inner.player_view.borrow().clone()
    }

    pub fn subscribe_player(&self) -> watch::Receiver<Option<PlayerViewModel>> {
        self.inner.player_view.clone()
    }

    pub fn library_view(&self) -> LibraryViewModel {
        self.inner.library_view.borrow().clone()
    }

    pub fn subscribe_library(&self) -> watch::Receiver<LibraryViewModel> {
        self.inner.library_view.clone()
    }

    pub fn tracklist_view(&self) -> TracklistViewModel {
        self.inner.tracklist_view.borrow().clone()
    }

    pub fn subscribe_tracklist(&self) -> watch::Receiver<TracklistViewModel> {
        self.inner.tracklist_view.clone()
    }

    pub fn search_view(&self) -> SearchBarViewModel {
        self.inner.search_view.borrow().clone()
    }

    pub fn subscribe_search(&self) -> watch::Receiver<SearchBarViewModel> {
        self.inner.search_view.clone()
    }

    pub fn tags_view(&self) -> TagsViewModel {
        self.inner.tags_view.borrow().clone()
    }

    pub fn subscribe_tags(&self) -> watch::Receiver<TagsViewModel> {
        self.inner.tags_view.clone()
    }

    pub fn status_view(&self) -> StatusViewModel {
        self.inner.status_view.borrow().clone()
    }

    pub fn subscribe_status(&self) -> watch::Receiver<StatusViewModel> {
        self.inner.status_view.clone()
    }

    pub fn replication_view(&self) -> ReplicationViewModel {
        self.inner.replication_view.borrow().clone()
    }

    pub fn subscribe_replication(&self) -> watch::Receiver<ReplicationViewModel> {
        self.inner.replication_view.clone()
    }

    pub fn library_info_view(&self) -> LibraryInfoViewModel {
        self.inner.library_info_view.borrow().clone()
    }

    pub fn subscribe_library_info(&self) -> watch::Receiver<LibraryInfoViewModel> {
        self.inner.library_info_view.clone()
    }

    pub fn set_search_query(&self, query: impl Into<String>) -> Result<(), AppError> {
        self.send(AppCommand::SetSearchQuery(query.into()))
    }

    pub fn clear_search(&self) -> Result<(), AppError> {
        self.send(AppCommand::SetSearchQuery(String::new()))
    }

    pub fn set_group_by(&self, group_by: LibraryGroupBy) -> Result<(), AppError> {
        self.send(AppCommand::SetGroupBy(group_by))
    }

    pub fn set_library_track_visible_range(
        &self,
        start: usize,
        end: usize,
    ) -> Result<(), AppError> {
        self.send(AppCommand::SetLibraryTrackVisibleRange { start, end })
    }

    pub fn toggle_sort(&self, attribute: TrackSortAttribute) -> Result<(), AppError> {
        self.send(AppCommand::ToggleSort(attribute))
    }

    pub fn select_track(&self, track_id: impl Into<TrackId>) -> Result<(), AppError> {
        self.send(AppCommand::SelectTrack(track_id.into()))
    }

    pub fn activate_track_from_view(
        &self,
        track_id: impl Into<TrackId>,
        shuffling: bool,
    ) -> Result<(), AppError> {
        self.send(AppCommand::ActivateTrackFromView {
            track_id: track_id.into(),
            shuffling,
        })
    }

    pub fn activate_tracklist_entry(&self, position: TrackListPosition) -> Result<(), AppError> {
        self.send(AppCommand::ActivateTracklistEntry(position))
    }

    pub fn play_track(&self, track_id: impl Into<TrackId>) -> Result<(), AppError> {
        self.send(AppCommand::PlayTrack(track_id.into()))
    }

    pub fn toggle_playback(&self) -> Result<(), AppError> {
        self.send(AppCommand::TogglePlayback)
    }

    pub fn snap_tracklist_to_current(&self) -> Result<(), AppError> {
        self.send(AppCommand::SnapTracklistToCurrent)
    }

    pub fn clear_tracklist(&self) -> Result<(), AppError> {
        self.send(AppCommand::ClearTracklist)
    }

    pub fn previous_playback(&self) -> Result<(), AppError> {
        self.send(AppCommand::Previous)
    }

    pub fn seek_playback(&self, position_ms: u64) -> Result<(), AppError> {
        self.send(AppCommand::Seek(position_ms))
    }

    pub fn skip_playback(&self) -> Result<(), AppError> {
        self.send(AppCommand::Skip)
    }

    pub fn restart_current_track(&self) -> Result<(), AppError> {
        self.send(AppCommand::RestartCurrentTrack)
    }

    pub fn import_path(&self, path: std::path::PathBuf) -> Result<(), AppError> {
        self.send(AppCommand::ImportPath(path))
    }

    pub fn refresh_library(&self) -> Result<(), AppError> {
        self.send(AppCommand::RefreshLibrary)
    }

    pub fn start_library_discovery(&self) -> Result<(), AppError> {
        self.send(AppCommand::StartLibraryDiscovery)
    }

    pub fn stop_library_discovery(&self) -> Result<(), AppError> {
        self.send(AppCommand::StopLibraryDiscovery)
    }

    pub fn submit_pairing_code(&self, code: impl Into<String>) -> Result<(), AppError> {
        self.send(AppCommand::SubmitPairingCode(code.into()))
    }

    pub fn start_pairing_server(&self) -> Result<(), AppError> {
        self.send(AppCommand::StartPairingServer)
    }

    pub fn cancel_pairing_server(&self) -> Result<(), AppError> {
        self.send(AppCommand::CancelPairingServer)
    }

    pub fn sync_library(&self, peer_id: impl Into<PeerId>) -> Result<(), AppError> {
        self.send(AppCommand::SyncLibrary(peer_id.into()))
    }

    pub fn sync_all_libraries(&self) -> Result<(), AppError> {
        self.send(AppCommand::SyncAllLibraries)
    }

    pub fn download_track_from_main_node(
        &self,
        track_id: impl Into<TrackId>,
    ) -> Result<(), AppError> {
        self.send(AppCommand::DownloadTrackFromMainNode {
            track_id: track_id.into(),
        })
    }

    pub fn download_tracks_from_main_node(&self, track_ids: Vec<TrackId>) -> Result<(), AppError> {
        self.send(AppCommand::DownloadTracksFromMainNode { track_ids })
    }

    pub fn download_track(
        &self,
        track_id: impl Into<TrackId>,
        peer_id: impl Into<PeerId>,
    ) -> Result<(), AppError> {
        self.send(AppCommand::DownloadTrack {
            track_id: track_id.into(),
            peer_id: peer_id.into(),
        })
    }

    pub fn download_tracks(
        &self,
        track_ids: Vec<TrackId>,
        peer_id: impl Into<PeerId>,
    ) -> Result<(), AppError> {
        self.send(AppCommand::DownloadTracks {
            track_ids,
            peer_id: peer_id.into(),
        })
    }

    pub fn download_tracks_with_tag(
        &self,
        tag_id: impl Into<TagId>,
        peer_id: impl Into<PeerId>,
    ) -> Result<(), AppError> {
        self.send(AppCommand::DownloadTracksWithTag {
            tag_id: tag_id.into(),
            peer_id: peer_id.into(),
        })
    }

    pub fn toggle_track_tag(
        &self,
        track_id: impl Into<TrackId>,
        tag_id: impl Into<TagId>,
    ) -> Result<(), AppError> {
        self.send(AppCommand::ToggleTrackTag {
            track_id: track_id.into(),
            tag_id: tag_id.into(),
        })
    }

    pub fn create_tag(&self, name: impl Into<String>) -> Result<(), AppError> {
        self.send(AppCommand::CreateTag {
            name: name.into(),
            track_id: None,
        })
    }

    pub fn create_tag_for_track(
        &self,
        name: impl Into<String>,
        track_id: impl Into<TrackId>,
    ) -> Result<(), AppError> {
        self.send(AppCommand::CreateTag {
            name: name.into(),
            track_id: Some(track_id.into()),
        })
    }

    pub fn set_selected_tags(
        &self,
        tags: Option<std::collections::HashSet<TagId>>,
    ) -> Result<(), AppError> {
        self.send(AppCommand::SetSelectedTags(tags))
    }

    pub fn refresh_peer_status(&self, peer_id: impl Into<PeerId>) -> Result<(), AppError> {
        self.send(AppCommand::RefreshPeerStatus(peer_id.into()))
    }

    pub fn refresh_all_peer_statuses(&self) -> Result<(), AppError> {
        self.send(AppCommand::RefreshAllPeerStatuses)
    }

    pub fn toggle_album_sort(&self, attribute: AlbumSortAttribute) -> Result<(), AppError> {
        self.send(AppCommand::ToggleAlbumSort(attribute))
    }

    pub fn view_album(&self, album_id: impl Into<AlbumId>) -> Result<(), AppError> {
        self.send(AppCommand::ViewAlbum(album_id.into()))
    }

    pub fn back_from_album(&self) -> Result<(), AppError> {
        self.send(AppCommand::BackFromAlbum)
    }

    pub fn view_artist(&self, artist_id: impl Into<ArtistId>) -> Result<(), AppError> {
        self.send(AppCommand::ViewArtist(artist_id.into()))
    }

    pub fn back_from_artist(&self) -> Result<(), AppError> {
        self.send(AppCommand::BackFromArtist)
    }

    fn send(&self, command: AppCommand) -> Result<(), AppError> {
        self.inner
            .commands
            .send(command)
            .map_err(|_| AppError::new("application controller is no longer running"))
    }
}

fn default_device_name() -> String {
    std::env::var("HOSTNAME")
        .or_else(|_| std::env::var("COMPUTERNAME"))
        .ok()
        .filter(|name| !name.trim().is_empty())
        .unwrap_or_else(|| "Tape".to_owned())
}

fn default_files_path_for_db(db_path: &Path) -> PathBuf {
    db_path
        .parent()
        .map(|parent| parent.join("files"))
        .unwrap_or_else(|| PathBuf::from("./files"))
}
