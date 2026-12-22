//! The app's playback commands, as commands to `tape_player::Playback`
//! (ADR 0007), and the views made from its state.
//!
//! The hard rule: a track whose file is not on this device is never played
//! nor queued. Lists are filtered to the tracks that are here before they
//! reach `Playback`, and a single track is checked.
//!
//! Command handlers only translate and send; one session task watches the
//! state and publishes the player and tracklist views, another shows
//! problems, and listen accounting reads the events (`accounting.rs`).

pub(crate) mod accounting;
pub(crate) mod listens;
pub(crate) mod source;

use std::collections::HashMap;
use std::sync::Arc;

use tape_catalog::Track;
use tape_core::{TrackFilter, TrackId, TrackQuery, TrackSort, ops};
use tape_player::{Command, PlaybackEvent, PlaybackState};
use tokio::sync::{broadcast, watch};

use crate::files::importer::Importer;
use crate::playback::source::LibraryTracks;
use crate::state::app::AppState;
use crate::{
    AppError, Order, Page, PlaybackCommand, PlayerVersion, PlayerViewModel, QueueSource,
    TrackRowViewModel, TracklistVersion, TracklistViewModel, duration_ms,
};

/// How many entries of the tape the tracklist view holds.
const TRACKLIST_ROWS: usize = 50;

#[derive(Default)]
pub(crate) struct PlayConfirmation {
    pending: Option<(u64, TrackQuery, Order, Option<ops::PlaySource>)>,
}

/// A UI intent enriched with the app's state before entering the worker queue.
#[derive(Debug)]
pub(crate) enum PlaybackRequest {
    Play {
        source: TrackQuery,
        order: Order,
        /// What the view was about, recorded once playback starts.
        intent: Option<ops::PlaySource>,
    },
    PlayNext(QueueSource),
    PlayTrackNow(TrackId),
    AddToQueue(QueueSource),
    ReadPage {
        start: Option<usize>,
    },
    Confirm {
        request_id: u64,
        replace: bool,
    },
    Seek {
        version: PlayerVersion,
        position_ms: u64,
    },
    TracklistCommand {
        version: TracklistVersion,
        command: Command,
    },
    Transport(Command),
}

impl PlaybackRequest {
    /// Called by the controller, before it handles subsequent navigation.
    /// Returns `None` when a play command is stale or its view has no rows.
    pub(crate) fn capture(
        state: &crate::state::catalog_state::CatalogState,
        command: PlaybackCommand,
    ) -> Option<Self> {
        let command = match command {
            PlaybackCommand::Play { version, order } => {
                if state.version != version {
                    return None;
                }
                return Some(Self::Play {
                    source: crate::catalog::listing_tracks_query(state)?,
                    intent: play_intent(state, &order),
                    order,
                });
            }
            PlaybackCommand::PlayCollection(page, order) => {
                let source = match (&page, &order) {
                    (Page::Artist(id), Order::Canonic | Order::Random) => {
                        crate::catalog::artist_own_tracks(id)
                    }
                    _ => crate::catalog::collection_tracks(&page),
                };
                return Some(Self::Play {
                    source,
                    intent: (!matches!(order, Order::StartingAt(_)))
                        .then(|| collection_intent(&page)),
                    order,
                });
            }
            PlaybackCommand::PlayTag(tag, order) => {
                return Some(Self::Play {
                    intent: (!matches!(order, Order::StartingAt(_)))
                        .then(|| tag_intent(&tag))
                        .flatten(),
                    source: TrackQuery::new()
                        .filter(TrackFilter::has_tag(tag))
                        .sort([TrackSort::TagOrder]),
                    order,
                });
            }
            PlaybackCommand::PlayNext(source) => return Some(Self::PlayNext(source)),
            PlaybackCommand::PlayTrackNow(id) => return Some(Self::PlayTrackNow(id)),
            PlaybackCommand::AddToQueue(source) => return Some(Self::AddToQueue(source)),
            PlaybackCommand::ConfirmTracklistReplacement {
                request_id,
                replace,
            } => {
                return Some(Self::Confirm {
                    request_id,
                    replace,
                });
            }
            PlaybackCommand::ReadTracklistPage { start } => {
                return Some(Self::ReadPage { start });
            }
            PlaybackCommand::Seek {
                version,
                position_ms,
            } => {
                return Some(Self::Seek {
                    version,
                    position_ms,
                });
            }
            PlaybackCommand::ActivateTracklistEntry {
                version,
                position,
                play,
            } => {
                return Some(Self::TracklistCommand {
                    version,
                    command: Command::Jump { position, play },
                });
            }
            PlaybackCommand::MoveTracklistEntry {
                version,
                from,
                to,
                queued,
            } => {
                return Some(Self::TracklistCommand {
                    version,
                    command: Command::Move { from, to, queued },
                });
            }
            PlaybackCommand::RemoveTracklistEntry { version, position } => {
                return Some(Self::TracklistCommand {
                    version,
                    command: Command::Remove(position),
                });
            }
            PlaybackCommand::Resume => Command::Play,
            PlaybackCommand::Pause => Command::Pause,
            PlaybackCommand::Stop => Command::Stop,
            PlaybackCommand::TogglePlayback => Command::Toggle,
            PlaybackCommand::Previous => Command::Previous,
            PlaybackCommand::Skip => Command::Next,
            PlaybackCommand::SetRepeat(repeat) => Command::SetRepeat(repeat),
            PlaybackCommand::ClearTracklist => Command::Clear,
            PlaybackCommand::ClearQueue => Command::ClearQueue,
        };
        Some(Self::Transport(command))
    }
}

/// What pressing Play or Shuffle in this view chooses to play (ADR 0001,
/// `RecordPlayIntent`): the library with exactly one tag selected (an album or
/// artist is played by `PlayCollection`). Starting at a track chooses nothing.
fn play_intent(
    state: &crate::state::catalog_state::CatalogState,
    order: &Order,
) -> Option<ops::PlaySource> {
    if matches!(order, Order::StartingAt(_)) {
        return None;
    }
    match state.library.selected_tags() {
        Some([tag]) => tag_intent(tag),
        _ => None,
    }
}

pub(crate) fn tag_intent(tag: &tape_core::TagId) -> Option<ops::PlaySource> {
    ops::TagId::try_from(tag).ok().map(ops::PlaySource::Tag)
}

fn collection_intent(page: &Page) -> ops::PlaySource {
    match page {
        Page::Album(id) => ops::PlaySource::Album(id.clone()),
        Page::Artist(id) => ops::PlaySource::Artist(id.clone()),
    }
}

/// Resolve one captured request, in the playback worker's queue order.
pub(crate) async fn handle(state: &AppState, request: PlaybackRequest) -> Result<(), AppError> {
    match request {
        PlaybackRequest::ReadPage { start } => {
            state.tracklist_page.send_if_modified(|page| {
                if *page == start {
                    false
                } else {
                    *page = start;
                    true
                }
            });
        }
        PlaybackRequest::Play {
            source,
            order,
            intent,
        } => {
            if state.playback.tracklist(|t| t.has_upcoming()).await {
                let mut confirmation = state.play_confirmation.lock().unwrap();
                let id = rand::random();
                confirmation.pending = Some((id, source, order, intent));
                state.tracklist.update(|v| v.replacement = Some(id));
            } else {
                cancel_confirmation(state);
                play_from_view(state, source, order, intent, None).await?;
            }
        }
        PlaybackRequest::Confirm {
            request_id,
            replace,
        } => {
            let pending = {
                let mut confirmation = state.play_confirmation.lock().unwrap();
                if confirmation
                    .pending
                    .as_ref()
                    .is_none_or(|p| p.0 != request_id)
                {
                    return Ok(());
                }
                let pending = confirmation.pending.take();
                state.tracklist.update(|v| v.replacement = None);
                pending
            };
            if let Some((_, source, order, intent)) = pending
                && replace
            {
                play_from_view(state, source, order, intent, None).await?;
            }
        }
        PlaybackRequest::PlayNext(source) => queue_source(state, source, true).await?,
        PlaybackRequest::PlayTrackNow(id) => {
            let track = op_id(&id)?;
            ensure_here(state, track).await?;
            cancel_confirmation(state);
            state.playback.command(Command::PlayTrack(track)).await;
        }
        PlaybackRequest::AddToQueue(source) => queue_source(state, source, false).await?,
        PlaybackRequest::Seek {
            version,
            position_ms,
        } => {
            if let Some(occurrence) = state.player_versions.raw_for(version) {
                state
                    .playback
                    .seek_occurrence(occurrence, position_ms)
                    .await;
            }
        }
        PlaybackRequest::TracklistCommand { version, command } => {
            let Some(expected) = state.tracklist_versions.raw_for(version) else {
                return Ok(());
            };
            let cancels_confirmation =
                matches!(command, Command::Move { .. } | Command::Remove(..));
            if state.playback.command_at_version(expected, command).await && cancels_confirmation {
                cancel_confirmation(state);
            }
        }
        PlaybackRequest::Transport(command) => {
            if matches!(command, Command::Clear | Command::ClearQueue) {
                cancel_confirmation(state);
            }
            transport(state, command).await;
        }
    }
    Ok(())
}

pub(crate) fn cancel_confirmation(state: &AppState) {
    state.play_confirmation.lock().unwrap().pending = None;
    state.tracklist.update(|v| v.replacement = None);
}

fn storage_error(error: impl std::fmt::Display) -> AppError {
    AppError::Failed(format!("tracklist: {error}"))
}

/// Resolve complete, consistent queries, one after the other, into a frozen disk source in bounded batches.
async fn prepare_source(
    state: &AppState,
    queries: impl IntoIterator<Item = TrackQuery>,
    selected: Option<ops::TrackId>,
) -> Result<(tape_player::Source<tape_player::Occurrence>, Option<usize>), AppError> {
    let mut builder = state.playback.source().await;
    let mut index = 0;
    let mut start = None;
    for query in queries {
        let query = TrackQuery {
            filter: crate::catalog::with_local(query.filter),
            ..query
        };
        let mut rows = state.library.catalog.track_id_rows(query).await?;
        while let Some(id) = rows.next().await? {
            let track = op_id(&id)?;
            if Some(track) == selected {
                start = Some(index);
            }
            builder
                .push_with(|id| tape_player::Occurrence { track, id })
                .map_err(storage_error)?;
            index += 1;
            if index % 128 == 0 {
                tokio::task::yield_now().await;
            }
        }
    }
    Ok((builder.finish().map_err(storage_error)?, start))
}

pub(crate) async fn play_from_view(
    state: &AppState,
    source: TrackQuery,
    order: Order,
    intent: Option<ops::PlaySource>,
    expected: Option<u64>,
) -> Result<(), AppError> {
    let selected = if let Order::StartingAt(id) = &order {
        let track = op_id(id)?;
        ensure_here(state, track).await?;
        Some(track)
    } else {
        None
    };
    let (mut source, mut start) = prepare_source(state, [source], selected).await?;
    if let Some(track) = selected
        && start.is_none()
    {
        let mut builder = state.playback.source().await;
        builder
            .push_with(|id| tape_player::Occurrence { track, id })
            .map_err(storage_error)?;
        source = builder.finish().map_err(storage_error)?;
        start = Some(0);
    }
    if source.is_empty() {
        if expected.is_some() {
            return Err(AppError::NotOnDevice);
        }
        return Ok(());
    }
    state.tracklist_page.send_if_modified(|page| {
        if page.is_none() {
            false
        } else {
            *page = None;
            true
        }
    });
    let command = Command::PlaySource {
        source,
        start: start.unwrap_or(0),
        shuffle: (order == Order::Random).then(rand::random),
    };
    if let Some(version) = expected {
        if !state.playback.command_at_version(version, command).await {
            return Err(AppError::Stale("tracklist changed"));
        }
    } else {
        state.playback.command(command).await;
    }
    // Off the playback worker: commands that follow must not wait for it.
    if let Some(intent) = intent {
        let written = state.clone();
        let runtime = tokio::runtime::Handle::current();
        state.spawn_session_task(&runtime, async move {
            match written.library.catalog.record_play_intent(intent).await {
                // The home page lists what was played.
                Ok(()) => written.track_stats_changed(),
                Err(error) => log::error!("play intent: {error}"),
            }
        });
    }
    Ok(())
}

async fn queue_source(state: &AppState, source: QueueSource, next: bool) -> Result<(), AppError> {
    if state.playback.tracklist(|t| t.is_empty()).await {
        log::error!("queue command without a tracklist");
        return Ok(());
    }
    let queries = match source {
        QueueSource::Track(id) => {
            ensure_here(state, op_id(&id)?).await?;
            vec![TrackQuery::new().filter(TrackFilter::id(id))]
        }
        QueueSource::Albums(ids) => ids
            .iter()
            .map(|id| crate::catalog::collection_tracks(&Page::Album(id.clone())))
            .collect(),
        QueueSource::Artists(ids) => ids
            .iter()
            .map(|id| crate::catalog::collection_tracks(&Page::Artist(id.clone())))
            .collect(),
        QueueSource::Tag(id) => vec![
            TrackQuery::new()
                .filter(TrackFilter::has_tag(id))
                .sort([TrackSort::TagOrder]),
        ],
    };
    let (source, _) = prepare_source(state, queries, None).await?;
    if source.is_empty() {
        return Err(AppError::Unavailable(
            "No tracks are available on the selected player",
        ));
    }
    cancel_confirmation(state);
    state
        .playback
        .command(Command::QueueSource { source, next })
        .await;
    Ok(())
}

/// A command for what is playing. It publishes nothing; the publisher task
/// follows the state.
pub(crate) async fn transport(state: &AppState, command: Command) {
    state.playback.command(command).await;
}

fn op_id(track_id: &TrackId) -> Result<ops::TrackId, AppError> {
    ops::TrackId::try_from(track_id).map_err(|_| AppError::Invalid("invalid track id".to_owned()))
}

async fn ensure_here(state: &AppState, track: ops::TrackId) -> Result<(), AppError> {
    let tracks = LibraryTracks {
        library: state.library.clone(),
        settings: state.device.settings.clone(),
    };
    match tracks.item(track).await {
        Some(_) => Ok(()),
        None => Err(AppError::NotOnDevice),
    }
}

/// The track the player view shows, read once: a move of the position or a
/// change of status republishes without touching the database.
struct CachedTrack {
    id: ops::TrackId,
    track_id: TrackId,
    title: String,
    artist: String,
    artists: Vec<tape_core::ArtistLink>,
    album: Option<String>,
    album_id: tape_core::AlbumId,
    duration_ms: Option<u64>,
    artwork: Option<crate::Artwork>,
    artwork_blob: Option<ops::BlobId>,
    /// The audio file `audio` was read from.
    audio_blob: ops::BlobId,
    audio: Option<tape_core::import::AudioProperties>,
    lyrics: Option<Arc<crate::TrackLyrics>>,
}

/// Watches the state and publishes the player and tracklist views. The only
/// publisher of those two nodes. The tracklist is rebuilt only when the
/// version changes or track metadata is edited; current metadata stays cached
/// across position updates.
pub(crate) async fn publish_loop(
    state: AppState,
    mut states: watch::Receiver<PlaybackState>,
    importer: Option<Arc<dyn Importer>>,
) {
    let mut commits = state.library.catalog.subscribe_commits();
    let mut files = state.device.row_changes.subscribe();
    let mut pages = state.tracklist_page.subscribe();
    let mut cached: Option<CachedTrack> = None;
    let mut version = u64::MAX;
    let mut page = *pages.borrow_and_update();
    let mut tracklist_dirty = true;
    loop {
        let snapshot = states.borrow_and_update().clone();
        let next_page = *pages.borrow_and_update();
        if next_page != page {
            page = next_page;
            tracklist_dirty = true;
        }
        let needs_tracklist = tracklist_dirty || version != snapshot.version;
        let publish_player = async {
            match player_view_model(&state, &snapshot, &mut cached, importer.as_ref()).await {
                Ok(player) => state.publish_player(player),
                Err(error) => {
                    state.publish_last_error(error);
                    cached = None;
                }
            }
        };
        if needs_tracklist {
            // Publish the current title as soon as it is ready, even while the
            // surrounding queue page is still loading.
            let ((), res) = tokio::join!(publish_player, tracklist_view_model(&state, page));
            match res {
                Ok(Some((raw, tracklist))) => {
                    state.tracklist.update(|view| {
                        let replacement = view.replacement;
                        *view = tracklist;
                        view.replacement = replacement;
                    });
                    version = raw;
                    tracklist_dirty = false;
                }
                Ok(None) => {}
                Err(error) => state.publish_last_error(error),
            }
        } else {
            publish_player.await;
        }
        tokio::select! {
            changed = states.changed() => if changed.is_err() { return; },
            changed = pages.changed() => if changed.is_err() { return; },
            changed = files.recv() => {
                match changed {
                    Ok(crate::files::downloads::RowChange::Finished(blob, _)) => {
                        if cached.as_ref().is_some_and(|t| t.artwork_blob == Some(blob) || t.audio_blob == blob) { cached = None; }
                        version = u64::MAX;
                    }
                    Err(broadcast::error::RecvError::Lagged(_)) => { cached = None; version = u64::MAX; }
                    _ => {}
                }
            }
            event = commits.recv() => {
                // The commits queued meanwhile are one reload, not many.
                let mut event = event;
                loop {
                    match &event {
                        Ok(commit) if commit.operations.iter().any(changes_a_track) => {
                            cached = None;
                            version = u64::MAX;
                        }
                        Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => {
                            cached = None;
                            version = u64::MAX;
                        }
                        Err(tokio::sync::broadcast::error::RecvError::Closed) => return,
                        _ => {}
                    }
                    match commits.try_recv() {
                        Ok(next) => event = Ok(next),
                        Err(tokio::sync::broadcast::error::TryRecvError::Lagged(n)) => {
                            event = Err(tokio::sync::broadcast::error::RecvError::Lagged(n));
                        }
                        Err(tokio::sync::broadcast::error::TryRecvError::Closed) => return,
                        Err(tokio::sync::broadcast::error::TryRecvError::Empty) => break,
                    }
                }
            }
        }
    }
}

/// Whether `operation` changes what the player and tracklist show of a
/// track. Not its loudness: the gain follows at the next window (ADR 0007).
fn changes_a_track(operation: &ops::Operation) -> bool {
    matches!(
        operation.kind,
        ops::OperationKind::SetTrackField { .. } | ops::OperationKind::DeleteTrack { .. }
    ) && !operation.kind.is_loudness()
}

async fn player_view_model(
    state: &AppState,
    snapshot: &PlaybackState,
    cached: &mut Option<CachedTrack>,
    importer: Option<&Arc<dyn Importer>>,
) -> Result<Option<PlayerViewModel>, AppError> {
    let version = state
        .player_versions
        .sync_optional(snapshot.current_occurrence);
    let Some(current) = snapshot.current else {
        *cached = None;
        return Ok(None);
    };
    let known = match cached {
        Some(known) if known.id == current => known,
        slot => {
            let Some(fresh) = current_track(state, current, importer).await? else {
                *slot = None;
                let _ = state.player_versions.sync_optional(None);
                return Ok(None);
            };
            slot.insert(fresh)
        }
    };
    Ok(Some(PlayerViewModel {
        version: version.unwrap_or_default(),
        track_id: Some(known.track_id.clone()),
        title: known.title.clone(),
        artist: known.artist.clone(),
        artists: known.artists.clone(),
        album: known.album.clone(),
        album_id: Some(known.album_id.clone()),
        state: playback_state(snapshot.status),
        position: snapshot.position,
        duration_ms: known.duration_ms,
        artwork: known.artwork.clone(),
        audio: known.audio.clone(),
        lyrics: known.lyrics.clone(),
    }))
}

async fn current_track(
    state: &AppState,
    current: ops::TrackId,
    importer: Option<&Arc<dyn Importer>>,
) -> Result<Option<CachedTrack>, AppError> {
    let track_id = TrackId::from(current);
    let Some(track) = state.library.catalog.track(&track_id).await? else {
        return Ok(None);
    };
    let audio = match (state.library.files.locate(track.blob_id).await?, importer) {
        (Some(path), Some(importer)) => {
            let importer = importer.clone();
            tokio::task::spawn_blocking(move || importer.audio_properties(&path))
                .await
                .ok()
                .flatten()
        }
        _ => None,
    };
    let artwork = match track.cover_art.as_ref() {
        Some(blob_id) => {
            let local = state.library.local_files([blob_id]).await?;
            state.library.artwork_lookup().get(Some(blob_id), &local)
        }
        None => None,
    };
    let lyrics = crate::TrackLyrics::from_stored(track.lyrics, track.timed_lyrics).map(Arc::new);
    Ok(Some(CachedTrack {
        id: current,
        track_id,
        title: track.title,
        artist: track.artists.display(),
        artists: tape_catalog::artist_links(&track.artists),
        album: track.album,
        album_id: track.album_id,
        duration_ms: Some(duration_ms(track.duration_seconds)),
        artwork,
        artwork_blob: track.cover_art,
        audio_blob: track.blob_id,
        audio,
        lyrics,
    }))
}

fn playback_state(status: tape_player::PlayerState) -> crate::PlaybackState {
    match status {
        tape_player::PlayerState::Stopped => crate::PlaybackState::Stopped,
        tape_player::PlayerState::Playing => crate::PlaybackState::Playing,
        tape_player::PlayerState::Paused => crate::PlaybackState::Paused,
    }
}

pub(crate) fn page_range(
    len: usize,
    head: Option<usize>,
    page: Option<usize>,
) -> std::ops::Range<usize> {
    let head = head.unwrap_or(0);
    let start = page
        .unwrap_or_else(|| head.saturating_sub(TRACKLIST_ROWS))
        .min(len.saturating_sub(1));
    let end = if page.is_some() {
        start + TRACKLIST_ROWS * 2
    } else {
        head + TRACKLIST_ROWS + 1
    };
    start..end.min(len)
}

async fn tracklist_view_model(
    state: &AppState,
    tape_page: Option<usize>,
) -> Result<Option<(u64, TracklistViewModel)>, AppError> {
    let (raw_version, total_count, head, start, entries, queue_len, repeat) = state
        .playback
        .tracklist(|tracklist| {
            let std::ops::Range { start, end } =
                page_range(tracklist.len(), tracklist.head(), tape_page);
            (
                tracklist.version(),
                tracklist.len(),
                tracklist.head(),
                start,
                tracklist.read(start..end),
                tracklist.queue_len(),
                tracklist.repeat(),
            )
        })
        .await;
    let Some(version) = state.tracklist_versions.version_for_monotonic(raw_version) else {
        return Ok(None);
    };
    let ids: Vec<TrackId> = entries
        .iter()
        .map(|entry| TrackId::from(entry.track))
        .collect();
    let rows = track_rows_for_queue(state, &ids).await?;
    Ok(Some((
        raw_version,
        TracklistViewModel {
            version,
            replacement: None,
            total_count,
            visible_range: start..start + rows.len(),
            rows,
            entries: entries.into_iter().map(|entry| entry.id).collect(),
            head,
            queue_len,
            repeat,
        },
    )))
}

pub(crate) async fn track_rows_for_queue(
    state: &AppState,
    queue: &[TrackId],
) -> Result<Vec<TrackRowViewModel>, AppError> {
    if queue.is_empty() {
        return Ok(Vec::new());
    }
    let tracks = state
        .library
        .catalog
        .tracks(TrackQuery::new().filter(TrackFilter::Ids(queue.to_vec())))
        .await?;
    let by_id: HashMap<&TrackId, &Track> = tracks.iter().map(|track| (&track.id, track)).collect();
    // Back in queue order; a track queued twice shows twice.
    let tracks: Vec<&Track> = queue
        .iter()
        .filter_map(|id| by_id.get(id).copied())
        .collect();
    // What the device has of their files, in one look.
    let local = state
        .library
        .local_files(
            tracks
                .iter()
                .flat_map(|track| [Some(&track.blob_id), track.cover_art.as_ref()])
                .flatten(),
        )
        .await?;
    let mut artwork = state.library.artwork_lookup();
    Ok(queue
        .iter()
        .map(|id| {
            let Some(track) = by_id.get(id).copied() else {
                return TrackRowViewModel {
                    id: id.clone(),
                    title: "Unavailable track".into(),
                    artist: String::new(),
                    artist_line: String::new(),
                    artist_id: None,
                    artists: Vec::new(),
                    album: None,
                    album_id: None,
                    track_number: None,
                    disc_number: None,
                    year: None,
                    artwork: None,
                    duration_ms: None,
                    listen_count: 0,
                    rating: None,
                    size_bytes: None,
                    blob: None,
                    file: crate::FileStatus::Missing,
                    reported_on: Vec::new(),
                };
            };
            let cover = track.cover_art.as_ref();
            let artwork = artwork.get(cover, &local);
            let artists = tape_catalog::artist_links(&track.artists);
            // The tape holds tracks that were here: no pending or failure to show.
            let file = local.file_status(
                Some(&track.blob_id),
                &crate::files::downloads::DownloadMarks::default(),
            );
            TrackRowViewModel {
                id: track.id.clone(),
                title: track.title.clone(),
                artist: track.artists.display(),
                artist_line: String::new(),
                artist_id: artists.first().map(|artist| artist.id.clone()),
                artists,
                album: track.album.clone(),
                album_id: Some(track.album_id.clone()),
                track_number: track.track_number,
                disc_number: track.disc_number,
                year: track.year,
                artwork,
                duration_ms: Some(duration_ms(track.duration_seconds)),
                listen_count: track.listen_count,
                rating: track.elo.map(|elo| elo.rating),
                size_bytes: Some(track.size_bytes),
                blob: Some(track.blob_id),
                file,
                // The tape holds tracks that are here: nothing to report.
                reported_on: Vec::new(),
            }
        })
        .collect())
}

/// Shows playback problems: a track whose file is not here, one the
/// player could not play, a player that could not be made. Its own task, so
/// the title read waits for nothing else. Ends with the event stream.
pub(crate) async fn problems_loop(state: AppState, mut events: broadcast::Receiver<PlaybackEvent>) {
    loop {
        match events.recv().await {
            Ok(PlaybackEvent::Missing(track)) => {
                let title = title(&state, track).await;
                state
                    .publish_last_error(AppError::Failed(format!("{title} is not on this device")));
            }
            Ok(PlaybackEvent::Failed { track, reason }) => {
                let title = title(&state, track).await;
                state
                    .publish_last_error(AppError::Failed(format!("cannot play {title}: {reason}")));
            }
            Ok(PlaybackEvent::Error(reason)) => {
                state.publish_last_error(AppError::Failed(reason));
            }
            Ok(_) => {}
            Err(broadcast::error::RecvError::Lagged(_)) => {}
            Err(broadcast::error::RecvError::Closed) => return,
        }
    }
}

async fn title(state: &AppState, track: ops::TrackId) -> String {
    match state.library.catalog.track(&track.into()).await {
        Ok(Some(track)) => track.title,
        _ => "a track".to_owned(),
    }
}

#[cfg(test)]
mod intent_tests {
    use super::*;
    use crate::state::catalog_state::CatalogState;
    use tape_core::TagId;

    fn tag(sequence: u32) -> TagId {
        ops::TagId(ops::OpId::new(ops::DeviceId(1), sequence)).into()
    }

    #[test]
    fn play_collection_captures_the_artists_own_tracks_and_intent() {
        let artist = tape_core::ArtistId::from("artist");
        let page = Page::Artist(artist.clone());
        let state = CatalogState::default();
        let Some(PlaybackRequest::Play {
            source,
            order,
            intent,
        }) = PlaybackRequest::capture(
            &state,
            PlaybackCommand::PlayCollection(page.clone(), Order::Random),
        )
        else {
            panic!("expected a play request");
        };
        assert_eq!(
            source.filter,
            TrackFilter::and(vec![
                TrackFilter::artist(artist.clone()),
                TrackFilter::album_credit(artist.clone()),
            ])
        );
        assert!(matches!(order, Order::Random));
        assert_eq!(intent, Some(ops::PlaySource::Artist(artist.clone())));

        let start = TrackId::from("track");
        let Some(PlaybackRequest::Play {
            source,
            order,
            intent,
        }) = PlaybackRequest::capture(
            &state,
            PlaybackCommand::PlayCollection(page, Order::StartingAt(start.clone())),
        )
        else {
            panic!("expected a play request");
        };
        assert_eq!(source.filter, TrackFilter::artist(artist));
        assert_eq!(order, Order::StartingAt(start));
        assert_eq!(intent, None);
    }

    #[test]
    fn play_drops_when_catalog_version_is_stale() {
        let mut state = CatalogState::default();
        let stale = state.version;
        state.show(crate::state::catalog_state::Shown::Artists, false);
        assert!(
            PlaybackRequest::capture(
                &state,
                PlaybackCommand::Play {
                    version: stale,
                    order: Order::Canonic,
                },
            )
            .is_none()
        );
        assert!(
            PlaybackRequest::capture(
                &state,
                PlaybackCommand::Play {
                    version: state.version,
                    order: Order::Canonic,
                },
            )
            .is_some()
        );
    }

    #[test]
    fn the_view_decides_what_playing_chooses() {
        let tag_view = |ids| crate::state::catalog_state::Shown::Tracks {
            selection: Some(crate::TagSelection::new(ids)),
            sort: crate::default_track_sort(),
        };
        let mut state = CatalogState::default();
        assert_eq!(play_intent(&state, &Order::Canonic), None);
        state.show(tag_view(vec![]), false);
        assert_eq!(play_intent(&state, &Order::Random), None);
        state.show(tag_view(vec![tag(1), tag(2)]), false);
        assert_eq!(play_intent(&state, &Order::Random), None);
        state.show(tag_view(vec![tag(1)]), false);
        let chosen = ops::PlaySource::Tag(ops::TagId::try_from(&tag(1)).unwrap());
        assert_eq!(play_intent(&state, &Order::Canonic), Some(chosen));
        assert_eq!(play_intent(&state, &Order::StartingAt("x".into())), None);
        state.show(tag_view(vec![TagId("not an id".into())]), false);
        assert_eq!(play_intent(&state, &Order::Canonic), None);
    }
}
