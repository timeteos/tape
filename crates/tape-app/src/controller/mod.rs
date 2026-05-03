mod artwork;
mod commands;
mod publish;
mod refresh;
mod replication;
mod row_buffer;
mod state;
mod tracklist;
mod util;

use std::sync::Arc;
use std::time::Duration;

use tape_catalog::Catalog;
use tape_playback::PlaybackEvent;
use tape_replication::DiscoveryEvent;
use tape_replication::{
    BlobDownloadSummary, ReplicationError, ReplicationManager, ReplicationServerHandle,
};
use tokio::sync::{broadcast, mpsc, watch};
use tokio::task::JoinHandle;
use tokio::time::MissedTickBehavior;

use crate::app_shell::AppCommand;
use crate::components::{AppStorage, BlobTransferService, PlaybackService};
use crate::connection::{ConnectionEvent, ConnectionService};
use crate::sync::SyncEngine;
use crate::{
    AppError, LibraryInfoViewModel, LibraryViewModel, PlayerViewModel, ReplicationViewModel,
    SearchBarViewModel, StatusViewModel, TagsViewModel, TracklistViewModel,
};

#[cfg(test)]
pub(crate) use artwork::find_sidecar_artwork_path;
pub(crate) use state::{DirtyViews, ProjectionState, TrackMetadata};
#[cfg(test)]
pub(crate) use state::{LIBRARY_TRACK_BUFFER_LEN, LIBRARY_TRACK_PUBLISH_LEN};
pub(crate) use tracklist::{
    AppTrackList, TrackKey, build_track_lookup, build_tracklist_from_view, tracklist_entry_kind,
};
pub(crate) use util::build_library_header;

pub(crate) struct AppController {
    pub(crate) catalog: Arc<Catalog>,
    pub(crate) playback: Arc<dyn PlaybackService>,
    pub(crate) blob_transfer: Arc<dyn BlobTransferService>,
    pub(crate) connection: Arc<dyn ConnectionService>,
    pub(crate) sync_engine: Arc<dyn SyncEngine>,
    pub(crate) storage: Arc<dyn AppStorage>,
    pub(crate) replication: Arc<ReplicationManager>,
    pub(crate) playback_events: broadcast::Receiver<PlaybackEvent>,
    pub(crate) commands: mpsc::UnboundedReceiver<AppCommand>,
    pub(crate) replication_events_tx: mpsc::UnboundedSender<ReplicationControllerEvent>,
    pub(crate) replication_events: mpsc::UnboundedReceiver<ReplicationControllerEvent>,
    pub(crate) player_view: watch::Sender<Option<PlayerViewModel>>,
    pub(crate) library_view: watch::Sender<LibraryViewModel>,
    pub(crate) tracklist_view: watch::Sender<TracklistViewModel>,
    pub(crate) search_view: watch::Sender<SearchBarViewModel>,
    pub(crate) tags_view: watch::Sender<TagsViewModel>,
    pub(crate) status_view: watch::Sender<StatusViewModel>,
    pub(crate) replication_view: watch::Sender<ReplicationViewModel>,
    pub(crate) library_info_view: watch::Sender<LibraryInfoViewModel>,
    pub(crate) library_name: String,
    pub(crate) state: ProjectionState,
    pub(crate) last_player_view: Option<PlayerViewModel>,
    pub(crate) last_library_view: LibraryViewModel,
    pub(crate) last_tracklist_view: TracklistViewModel,
    pub(crate) last_search_view: SearchBarViewModel,
    pub(crate) last_tags_view: TagsViewModel,
    pub(crate) last_status_view: StatusViewModel,
    pub(crate) last_replication_view: ReplicationViewModel,
    pub(crate) last_library_info_view: LibraryInfoViewModel,
    pub(crate) library_discovery_task: Option<JoinHandle<()>>,
    pub(crate) _replication_server: ReplicationServerHandle,
}

#[derive(Debug)]
pub(crate) enum ReplicationControllerEvent {
    Connection(ConnectionEvent),
    Discovery(DiscoveryEvent),
    DownloadTracksFinished {
        peer_id: crate::PeerId,
        track_ids: Vec<tape_core::TrackId>,
        result: Result<BlobDownloadSummary, ReplicationError>,
    },
    DownloadAlbumArtworkFinished {
        peer_id: crate::PeerId,
        result: Result<BlobDownloadSummary, ReplicationError>,
    },
}

impl AppController {
    pub(crate) async fn bootstrap(
        catalog: Arc<Catalog>,
        playback: Arc<dyn PlaybackService>,
        blob_transfer: Arc<dyn BlobTransferService>,
        connection: Arc<dyn ConnectionService>,
        sync_engine: Arc<dyn SyncEngine>,
        replication: Arc<ReplicationManager>,
        storage: Arc<dyn AppStorage>,
        playback_events: broadcast::Receiver<PlaybackEvent>,
        commands: mpsc::UnboundedReceiver<AppCommand>,
        player_view: watch::Sender<Option<PlayerViewModel>>,
        library_view: watch::Sender<LibraryViewModel>,
        tracklist_view: watch::Sender<TracklistViewModel>,
        search_view: watch::Sender<SearchBarViewModel>,
        tags_view: watch::Sender<TagsViewModel>,
        status_view: watch::Sender<StatusViewModel>,
        replication_view: watch::Sender<ReplicationViewModel>,
        library_info_view: watch::Sender<LibraryInfoViewModel>,
        library_name: String,
    ) -> Result<Self, AppError> {
        let (replication_events_tx, replication_events) = mpsc::unbounded_channel();
        let mut connection_events = connection.subscribe();
        let connection_event_tx = replication_events_tx.clone();
        tokio::spawn(async move {
            loop {
                match connection_events.recv().await {
                    Ok(event) => {
                        if connection_event_tx
                            .send(ReplicationControllerEvent::Connection(event))
                            .is_err()
                        {
                            break;
                        }
                    }
                    Err(broadcast::error::RecvError::Lagged(_)) => {}
                    Err(broadcast::error::RecvError::Closed) => break,
                }
            }
        });

        let replication_server = replication
            .start_replication_server(catalog.clone())
            .await?;
        let mut this = Self {
            catalog,
            playback,
            blob_transfer,
            connection,
            sync_engine,
            storage,
            replication,
            playback_events,
            commands,
            replication_events_tx,
            replication_events,
            player_view,
            library_view,
            tracklist_view,
            search_view,
            tags_view,
            status_view,
            replication_view,
            library_info_view,
            library_name,
            state: ProjectionState::new(),
            last_player_view: None,
            last_library_view: LibraryViewModel::default(),
            last_tracklist_view: TracklistViewModel::default(),
            last_search_view: SearchBarViewModel::default(),
            last_tags_view: TagsViewModel::default(),
            last_status_view: StatusViewModel::default(),
            last_replication_view: ReplicationViewModel::default(),
            last_library_info_view: LibraryInfoViewModel::default(),
            library_discovery_task: None,
            _replication_server: replication_server,
        };

        this.restore_known_peers_from_catalog().await?;
        this.refresh_all_peer_statuses().await?;
        this.sync_engine.start().await?;
        this.sync_engine
            .request_sync_all_available(crate::SyncReason::Startup)
            .await?;
        if let Err(error) = this.start_missing_album_artwork_downloads().await {
            this.state.last_error = Some(error.message);
        }
        this.refresh_playback_state().await?;
        this.refresh_library_rows().await?;
        this.refresh_tags().await?;
        this.refresh_album_rows().await?;
        this.refresh_artist_rows().await?;
        this.publish_if_changed(DirtyViews::all());
        Ok(this)
    }

    pub(crate) async fn run(mut self) {
        let mut playback_tick = tokio::time::interval(Duration::from_millis(500));
        playback_tick.set_missed_tick_behavior(MissedTickBehavior::Skip);

        loop {
            tokio::select! {
                command = self.commands.recv() => {
                    let Some(command) = command else {
                        break;
                    };
                    let dirty = self.handle_command(command).await;
                    self.publish_if_changed(dirty);
                }
                event = self.replication_events.recv() => {
                    let Some(event) = event else {
                        break;
                    };
                    let dirty = self.handle_replication_event(event).await;
                    self.publish_if_changed(dirty);
                }
                _ = playback_tick.tick() => {
                    let before = self.library_selection_signature();
                    let result = self.refresh_playback_state().await;
                    let mut dirty = DirtyViews::player();
                    if self.library_selection_signature() != before {
                        dirty = dirty.with_library();
                    }
                    if self.capture_result(result) {
                        dirty = dirty.with_status();
                    }
                    self.publish_if_changed(dirty);
                }
                event = self.playback_events.recv() => {
                    match event {
                        Ok(event) => {
                            let dirty = self.handle_playback_event(event).await;
                            self.publish_if_changed(dirty);
                        }
                        Err(broadcast::error::RecvError::Lagged(_)) => {
                            let before = self.library_selection_signature();
                            let result = self.refresh_playback_state().await;
                            let mut dirty = DirtyViews::player();
                            if self.library_selection_signature() != before {
                                dirty = dirty.with_library();
                            }
                            if self.capture_result(result) {
                                dirty = dirty.with_status();
                            }
                            self.publish_if_changed(dirty);
                        }
                        Err(broadcast::error::RecvError::Closed) => break,
                    }
                }
            }
        }
    }
}
