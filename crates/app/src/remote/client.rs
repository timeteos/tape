//! One worker per selection. Dropping its sender cancels observation. Commands
//! carry the session seen at dispatch, even if a reconnect races their delivery.
use super::*;
use crate::{TracklistVersion, playback::track_rows_for_queue};
use std::time::{Duration, Instant};

/// How long the selected player may stay unreachable before this device is
/// selected again: enough for a phone just unlocked to be back on Wi-Fi.
const RECONNECT_FOR: Duration = Duration::from_secs(5);

pub(super) struct Selection {
    tx: mpsc::Sender<(u64, Action)>,
    session: Option<u64>,
    local_only: bool,
}
fn peer(s: &AppState, id: &str) -> AppResult<PeerId> {
    s.library_info
        .read(|v| {
            v.devices
                .iter()
                .find(|d| d.id == id && !d.this_device)
                .map(|d| PeerId(d.peer.clone()))
        })
        .ok_or(AppError::Stale("Player unavailable"))
}
async fn call(s: &AppState, p: &PeerId, r: Request<Action>) -> Result<Reply, String> {
    let n = s.device.network.as_ref().ok_or("Offline")?;
    if !n.peers.is_member(p) {
        return Err("Device removed".into());
    }
    let reply = tape_remote::call(&*n.lan, p, &s.library.info.library_id.0, r).await?;
    if !n.peers.is_member(p) {
        return Err("Device removed".into());
    }
    Ok(reply)
}
async fn command(
    s: &AppState,
    peer: &PeerId,
    session: u64,
    action: Action,
) -> Result<Reply, String> {
    let lane = s
        .remote
        .outbound
        .lock()
        .unwrap()
        .entry(peer.clone())
        .or_default()
        .clone();
    let _guard = lane.lock().await;
    call(
        s,
        peer,
        Request::Command {
            session,
            controller: s.remote.session,
            sequence: s.remote.seq.fetch_add(1, Ordering::Relaxed),
            action,
        },
    )
    .await
}

pub(crate) fn set_volume(
    s: &AppState,
    device: String,
    session: String,
    output: String,
    percent: u8,
) -> AppResult<()> {
    let peer = peer(s, &device)?;
    let offered = s.remote.view.read(|v| {
        v.status.summaries.get(&device).is_some_and(|summary| {
            summary.session == session && summary.outputs.iter().any(|o| o.id == output)
        })
    });
    if !offered || percent > 100 {
        return Err(AppError::Stale("Output changed"));
    }
    let session = session
        .parse()
        .map_err(|_| AppError::Stale("Player changed"))?;
    let state = s.clone();
    s.spawn_session_task(&tokio::runtime::Handle::current(), async move {
        if let Err(e) | Ok(Reply::Refused(e)) =
            command(&state, &peer, session, Action::Volume { output, percent }).await
        {
            state.publish_last_error(AppError::Failed(e));
        }
        state.remote.refresh_picker.notify_one();
    });
    Ok(())
}
pub(crate) fn quick(s: &AppState, id: String, play: bool) -> AppResult<()> {
    let c = if play {
        PlaybackCommand::Resume
    } else {
        PlaybackCommand::Pause
    };
    if s.library_info.read(|v| v.device_id == id) {
        s.queue_playback(
            s.read_catalog_state(|v| crate::playback::PlaybackRequest::capture(v, c))
                .unwrap(),
        );
        return Ok(());
    }
    let p = peer(s, &id)?;
    let session = s.remote.view.read(|v| {
        v.status
            .summaries
            .get(&id)
            .and_then(|summary| summary.session.parse().ok())
    });
    let state = s.clone();
    s.spawn_session_task(&tokio::runtime::Handle::current(), async move {
        let result = async {
            // The picker can close before its tap is dispatched.
            let session = if let Some(session) = session {
                session
            } else {
                let Reply::Summary(summary) = call(&state, &p, Request::Summary).await? else {
                    return Err("Invalid response".into());
                };
                summary
                    .session
                    .parse()
                    .map_err(|_| "Invalid player session")?
            };
            command(&state, &p, session, Action::Playback(c)).await
        }
        .await;
        state.remote.refresh_picker.notify_one();
        if let Err(e) | Ok(Reply::Refused(e)) = result {
            state.publish_last_error(AppError::Failed(e))
        }
    });
    Ok(())
}
pub(super) async fn picker(s: AppState) {
    let mut open = s.remote.picker.subscribe();
    let mut foreground = s.remote.foreground.subscribe();
    loop {
        if !*open.borrow_and_update() || !*foreground.borrow_and_update() {
            s.remote.view.update(|v| v.status.summaries.clear());
            tokio::select! {
                _ = open.changed() => {},
                _ = foreground.changed() => {},
            }
            continue;
        }
        let devices = s.library_info.read(|v| v.devices.clone());
        let selected = s.remote.view.read(|v| v.status.device.clone());
        let mut tasks = tokio::task::JoinSet::new();
        let mut summaries = HashMap::new();
        for d in devices {
            if d.this_device {
                summaries.insert(d.id, s.player.read(|p| server::summary(p.as_ref())));
            } else if d.sync.can_provide_files() || selected.as_ref() == Some(&d.id) {
                let state = s.clone();
                tasks.spawn(async move {
                    (d.id, call(&state, &PeerId(d.peer), Request::Summary).await)
                });
            }
        }
        let _ = tokio::time::timeout(Duration::from_secs(2), async {
            while let Some(r) = tasks.join_next().await {
                if let Ok((id, Ok(Reply::Summary(summary)))) = r {
                    summaries.insert(id, summary);
                }
            }
        })
        .await;
        s.remote.view.update(|v| v.status.summaries = summaries);
        tokio::select! {
            _ = open.changed() => {},
            _ = foreground.changed() => {},
            _ = s.remote.refresh_picker.notified() => {},
            _ = tokio::time::sleep(Duration::from_secs(2)) => {},
        }
    }
}
pub(crate) fn select(s: &AppState, id: Option<String>) -> AppResult<()> {
    let target = id.as_deref().map(|id| peer(s, id)).transpose()?;
    let device = id
        .as_ref()
        .map(|id| u64::from_str_radix(id, 16).map(tape_core::ops::DeviceId))
        .transpose()
        .map_err(|_| AppError::Invalid("Invalid device".into()))?;
    let mut selection = s.remote.selection.lock().unwrap();
    let local_only = show(s, &mut selection, id, device);
    if let Some(p) = target {
        let (tx, rx) = mpsc::channel(32);
        *selection = Some(Selection {
            tx,
            session: None,
            local_only,
        });
        s.spawn_session_task(
            &tokio::runtime::Handle::current(),
            run(s.clone(), p, device.unwrap(), rx),
        );
    }
    Ok(())
}
/// Ends the selection and shows the player `id`, not connected yet (`None`:
/// this device). Returns the catalog's own "local only", for when this device
/// is selected again.
fn show(
    s: &AppState,
    selection: &mut Option<Selection>,
    id: Option<String>,
    device: Option<tape_core::ops::DeviceId>,
) -> bool {
    let local_only = selection.take().map_or_else(
        || s.read_catalog_state(|v| v.library.local_only),
        |v| v.local_only,
    );
    crate::playback::cancel_confirmation(s);
    s.update_catalog_state(|v| {
        v.availability_device = device;
        v.show(v.library.shown.clone(), device.is_none() && local_only);
        v.version = crate::CatalogVersion::next();
    });
    s.projections().refresh_search();
    s.remote.view.update(|v| {
        v.status.device = id;
        v.status.available.clear();
        v.status.connected = false;
        v.player = None;
        v.tracklist = Default::default();
    });
    local_only
}
pub(crate) fn send(s: &AppState, c: PlaybackCommand) -> AppResult<()> {
    let guard = s.remote.selection.lock().unwrap();
    let target = guard.as_ref().ok_or(AppError::Stale("Selection changed"))?;
    // Not connected: the UIs say so, and the worker reconnects or gives up.
    let Some(session) = target.session else {
        return Ok(());
    };
    let action = match c {
        PlaybackCommand::Play { version, order } => s
            .read_catalog_state(|v| {
                if v.version != version {
                    return None;
                }
                let tag = match v.library.selected_tags() {
                    Some([tag]) if !matches!(order, Order::StartingAt(_)) => Some(tag.clone()),
                    _ => None,
                };
                Some(Action::Listing {
                    query: crate::catalog::listing_tracks_query(v)?,
                    order,
                    tag,
                })
            })
            .ok_or(AppError::Stale("Catalog changed"))?,
        PlaybackCommand::TogglePlayback => Action::Playback(
            if s.remote
                .view
                .read(|v| v.player.as_ref().is_some_and(|p| p.position.moving))
            {
                PlaybackCommand::Pause
            } else {
                PlaybackCommand::Resume
            },
        ),
        other => Action::Playback(other),
    };
    target
        .tx
        .try_send((session, action))
        .map_err(|_| AppError::Failed("Player busy".into()))
}

#[derive(Default)]
struct Mirror {
    since: Option<(u64, u64)>,
    list: Option<u64>,
    catalog_revision: Option<(u64, u64)>,
    page: Option<usize>,
    player: Option<(PlayerVersion, PlayerViewModel)>,
    queue: Option<(TracklistVersion, TracklistViewModel)>,
    prompt: Option<u64>,
    available: Vec<String>,
}
impl Mirror {
    fn translate(&mut self, action: &mut Action) -> bool {
        let Action::Playback(c) = action else {
            return true;
        };
        match c {
            PlaybackCommand::Seek { version, .. } => {
                let Some((token, p)) = &self.player else {
                    return false;
                };
                if *version != p.version {
                    return false;
                }
                *version = *token;
            }
            PlaybackCommand::ActivateTracklistEntry { version, .. }
            | PlaybackCommand::MoveTracklistEntry { version, .. }
            | PlaybackCommand::RemoveTracklistEntry { version, .. } => {
                let Some((token, q)) = &self.queue else {
                    return false;
                };
                if *version != q.version {
                    return false;
                }
                *version = *token;
            }
            _ => {}
        }
        true
    }
    async fn refresh(
        &mut self,
        s: &AppState,
        p: &PeerId,
        device: tape_core::ops::DeviceId,
    ) -> Result<bool, String> {
        let Reply::State {
            session,
            revision,
            list,
            player,
            prompt,
        } = call(
            s,
            p,
            Request::Watch {
                since: self.since,
                prompt: self.prompt,
            },
        )
        .await?
        else {
            return Err("Invalid player state".into());
        };
        if self.since.is_some_and(|(id, _)| id != session) {
            *self = Self::default();
        }
        let catalog_revision = s.projections().availability_revision();
        if self.since == Some((session, revision))
            && self.list == Some(list)
            && self.catalog_revision == Some(catalog_revision)
            && self.prompt == prompt
            && player.as_ref().is_none_or(|now| !now.moving)
        {
            return Ok(false);
        }
        self.prompt = prompt;
        if let Some(now) = player {
            let same = self.player.as_ref().filter(|(v, _)| *v == now.version);
            if same.is_none() || self.catalog_revision != Some(catalog_revision) {
                let version = same.map_or_else(PlayerVersion::next, |(_, view)| view.version);
                let row = track_rows_for_queue(s, std::slice::from_ref(&now.track))
                    .await
                    .map_err(|e| e.to_string())?
                    .remove(0);
                self.player = Some((
                    now.version,
                    PlayerViewModel {
                        version,
                        track_id: Some(now.track),
                        album_id: row.album_id,
                        artists: row.artists,
                        artwork: row.artwork,
                        ..Default::default()
                    },
                ));
            }
            let (_, view) = self.player.as_mut().unwrap();
            view.state = now.state;
            view.title = now.title;
            view.artist = now.artist;
            view.album = now.album;
            view.duration_ms = now.duration;
            view.position = crate::Position {
                ms: now.position,
                at: Instant::now(),
                moving: now.moving,
            };
        } else {
            self.player = None
        }
        if self.list != Some(list) || self.catalog_revision != Some(catalog_revision) {
            let reply = call(
                s,
                p,
                Request::Page {
                    session,
                    start: self.page,
                    version: list,
                },
            )
            .await?;
            // A simultaneous edit invalidates this page. Request current state
            // immediately without reporting a disconnection.
            if matches!(reply, Reply::Changed) {
                self.since = Some((session, 0));
                return Ok(false);
            }
            let Reply::Page {
                token,
                total,
                start,
                head,
                queued,
                repeat,
                entries,
            } = reply
            else {
                return Err("Invalid queue".into());
            };
            let (entries, ids): (Vec<_>, Vec<_>) = entries.into_iter().unzip();
            let rows = track_rows_for_queue(s, &ids)
                .await
                .map_err(|e| e.to_string())?;
            let blobs = rows.iter().filter_map(|row| row.blob).collect::<Vec<_>>();
            let reports = s
                .library
                .catalog
                .reported_availability(device, &blobs, &[], &[], None)
                .await
                .map_err(|e| e.to_string())?;
            self.available = rows
                .iter()
                .filter(|row| row.blob.is_some_and(|b| reports.blobs.contains(&b)))
                .map(|row| row.id.0.clone())
                .collect();
            let version = self
                .queue
                .as_ref()
                .filter(|(old, _)| *old == token)
                .map_or_else(TracklistVersion::next, |(_, v)| v.version);
            self.queue = Some((
                token,
                TracklistViewModel {
                    version,
                    total_count: total,
                    head,
                    repeat,
                    queue_len: queued,
                    visible_range: start..start + rows.len(),
                    entries,
                    rows,
                    replacement: None,
                },
            ));
            self.list = Some(list);
            self.catalog_revision = Some(catalog_revision);
        }
        self.since = Some((session, revision));
        Ok(true)
    }
}
async fn run(
    s: AppState,
    p: PeerId,
    device: tape_core::ops::DeviceId,
    mut rx: mpsc::Receiver<(u64, Action)>,
) {
    let mut mirror = Mirror::default();
    let mut foreground = s.remote.foreground.subscribe();
    // While not connected: when to give up.
    let mut give_up = Some(tokio::time::Instant::now() + RECONNECT_FOR);
    loop {
        if !*foreground.borrow_and_update() {
            tokio::select! {
                _ = foreground.changed() => {},
                msg = rx.recv() => if msg.is_none() { return },
            }
            // The time in the background does not count.
            give_up = give_up.map(|_| tokio::time::Instant::now() + RECONNECT_FOR);
            continue;
        }
        let result = tokio::select! {
            biased;
            _ = foreground.changed() => {
                mirror.since = mirror.since.map(|(session, _)| (session, 0));
                continue;
            }
            msg = rx.recv() => {
                let Some((session, mut action)) = msg else { return };
                if rx.is_closed() { return }
                if mirror.since.is_none_or(|(id, _)| id != session) { continue }
                if let Action::Playback(PlaybackCommand::ReadTracklistPage { start }) = action {
                    mirror.page = start;
                    mirror.list = None;
                } else if mirror.translate(&mut action) {
                    let replaces = matches!(&action, Action::Listing { .. } | Action::Playback(
                        PlaybackCommand::PlayCollection(..) | PlaybackCommand::PlayTag(..)
                        | PlaybackCommand::ConfirmTracklistReplacement { replace: true, .. }
                    ));
                    let answering = matches!(&action, Action::Playback(PlaybackCommand::ConfirmTracklistReplacement { .. }));
                    match command(&s, &p, session, action).await {
                        Ok(Reply::Done(prompt)) => {
                            if replaces && prompt.is_none() {
                                mirror.page = None;
                                mirror.list = None;
                            }
                            if answering || replaces { mirror.prompt = prompt; }
                        }
                        Ok(Reply::Refused(error)) => {
                            if rx.is_closed() { return }
                            if answering { mirror.prompt = None; }
                            s.publish_last_error(AppError::Failed(error));
                        }
                        Err(e) => {
                            // Drop queued actions after an uncertain command. Require
                            // fresh state before accepting another one.
                            let mut selection = s.remote.selection.lock().unwrap();
                            if rx.is_closed() { return }
                            if let Some(target) = selection.as_mut() { target.session = None; }
                            while rx.try_recv().is_ok() {}
                            mirror.prompt = None;
                            log::warn!("remote command failed: {e}");
                        }
                        _ => {}
                    }
                }
                if let Some((_, rev)) = mirror.since.as_mut() { *rev = 0; }
                continue;
            }
            result = mirror.refresh(&s, &p, device) => result,
            () = async {
                match give_up {
                    Some(at) => tokio::time::sleep_until(at).await,
                    None => std::future::pending().await,
                }
            } => {
                let mut selection = s.remote.selection.lock().unwrap();
                if !rx.is_closed() {
                    show(&s, &mut selection, None, None);
                }
                return;
            }
        };
        if matches!(result, Ok(false)) {
            continue;
        }
        let connected = result.is_ok();
        if connected {
            give_up = None;
        } else {
            mirror = Mirror::default();
            give_up.get_or_insert_with(|| tokio::time::Instant::now() + RECONNECT_FOR);
        }
        {
            let mut selected = s.remote.selection.lock().unwrap();
            if rx.is_closed() {
                return;
            }
            let Some(target) = selected.as_mut() else {
                return;
            };
            target.session = mirror.since.map(|(session, _)| session);
            s.remote.view.update(|v| {
                v.status.connected = connected;
                v.status.available = mirror.available.clone();
                v.player = mirror.player.as_ref().map(|(_, p)| p.clone());
                v.tracklist = mirror
                    .queue
                    .as_ref()
                    .map(|(_, q)| q.clone())
                    .unwrap_or_default();
                v.tracklist.replacement = mirror.prompt;
            });
        }
        if !connected {
            tokio::time::sleep(Duration::from_secs(2)).await
        }
    }
}
