//! Only the authenticated member's own requests can answer its pending prompt.
use super::*;
use crate::playback::{self, PlaybackRequest};
use std::time::{Duration, Instant};

#[derive(Default)]
pub(super) struct History {
    seen: HashMap<PeerId, std::collections::VecDeque<(u64, u64)>>,
    pending: HashMap<PeerId, Pending>,
}
struct Pending {
    id: u64,
    controller: u64,
    version: u64,
    until: Instant,
    request: PlaybackRequest,
}
fn member(s: &AppState, p: &PeerId) -> Result<(), String> {
    if s.device
        .network
        .as_ref()
        .is_some_and(|n| n.peers.is_member(p))
    {
        Ok(())
    } else {
        Err("Not an active member".into())
    }
}
pub(super) async fn respond(
    s: AppState,
    peer: PeerId,
    request: Request<Action>,
) -> Result<Reply, String> {
    member(&s, &peer)?;
    let session = s.remote.session;
    let response = match request {
        Request::Summary => {
            let mut view = s.player.read(|p| summary(p.as_ref()));
            view.session = session.to_string();
            if let Some(volume) = s.volume.clone() {
                view.outputs = tokio::task::spawn_blocking(move || volume.outputs())
                    .await
                    .unwrap_or_default();
            }
            Reply::Summary(view)
        }
        Request::Watch { since, prompt } => {
            let mut rx = s.remote.revision.subscribe();
            if since == Some((session, *rx.borrow_and_update())) {
                let peers = &s.device.network.as_ref().ok_or("Offline")?.peers;
                let changed = peers.membership_changed.notified();
                member(&s, &peer)?;
                tokio::select! {
                    _ = changed => {},
                    _ = tokio::time::sleep(Duration::from_secs(3)) => {},
                    _ = rx.changed() => {},
                }
            }
            let revision = *rx.borrow();
            let list = s.playback.state().borrow().version;
            let player = s.player.read(|p| {
                let p = p.as_ref()?;
                Some(Now {
                    version: p.version,
                    track: p.track_id.clone()?,
                    title: p.title.clone(),
                    artist: p.artist.clone(),
                    album: p.album.clone(),
                    state: p.state,
                    position: p.position.now(),
                    moving: p.position.moving,
                    duration: p.duration_ms,
                })
            });
            let prompt = prompt.filter(|id| {
                s.remote
                    .server
                    .lock()
                    .unwrap()
                    .pending
                    .get(&peer)
                    .is_some_and(|p| p.id == *id && p.version == list && p.until > Instant::now())
            });
            Reply::State {
                prompt,
                session,
                revision,
                list,
                player,
            }
        }
        Request::Page {
            session: id,
            start,
            version,
        } if id == session => {
            s.playback
                .tracklist(|t| {
                    if t.version() != version {
                        return Ok::<_, String>(Reply::Changed);
                    }
                    let head = t.head();
                    let std::ops::Range { start, end } = playback::page_range(t.len(), head, start);
                    let token = s
                        .tracklist_versions
                        .version_for_monotonic(version)
                        .ok_or("Tracklist changed")?;
                    Ok(Reply::Page {
                        token,
                        total: t.len(),
                        start,
                        head,
                        queued: t.queue_len(),
                        repeat: t.repeat(),
                        entries: t
                            .read(start..end)
                            .into_iter()
                            .map(|e| (e.id, TrackId::from(e.track)))
                            .collect(),
                    })
                })
                .await?
        }
        Request::Command {
            session: id,
            controller,
            sequence,
            action,
        } if id == session => {
            let _guard = s.remote.commands.lock().await;
            member(&s, &peer)?;
            {
                let mut history = s.remote.server.lock().unwrap();
                history.pending.retain(|_, p| p.until > Instant::now());
                // Retain recent controller sessions across phone restarts.
                let sessions = history.seen.entry(peer.clone()).or_default();
                if let Some(index) = sessions.iter().position(|(id, _)| *id == controller) {
                    if sequence <= sessions[index].1 {
                        return Err("Duplicate or stale request".into());
                    }
                    sessions.remove(index);
                }
                sessions.push_front((controller, sequence));
                sessions.truncate(32);
            }
            match apply(&s, &peer, controller, action).await {
                Ok(prompt) => Reply::Done(prompt),
                Err(error) => Reply::Refused(error.to_string()),
            }
        }
        _ => return Err("Player session changed".into()),
    };
    member(&s, &peer)?;
    Ok(response)
}
pub(super) fn summary(p: Option<&PlayerViewModel>) -> Summary {
    p.map(|p| Summary {
        title: p.title.clone(),
        artist: p.artist.clone(),
        playing: p.position.moving,
        ..Default::default()
    })
    .unwrap_or_default()
}
async fn apply(
    s: &AppState,
    peer: &PeerId,
    controller: u64,
    action: Action,
) -> AppResult<Option<u64>> {
    let stale = AppError::Stale("The remote tracklist changed");
    let (version, upcoming) = s
        .playback
        .tracklist(|t| (t.version(), t.has_upcoming()))
        .await;
    let mut confirmed = false;
    let request = match action {
        Action::Volume { output, percent } => {
            if percent > 100 {
                return Err(AppError::Invalid("Invalid volume".into()));
            }
            let volume = s
                .volume
                .clone()
                .ok_or(AppError::Unavailable("Volume unavailable"))?;
            let state = s.clone();
            let peer = peer.clone();
            tokio::task::spawn_blocking(move || {
                member(&state, &peer)?;
                volume.set(&output, percent)
            })
            .await
            .map_err(|e| AppError::Failed(e.to_string()))?
            .map_err(AppError::Failed)?;
            return Ok(None);
        }

        Action::Listing { query, order, tag } => PlaybackRequest::Play {
            source: query,
            order,
            intent: tag.as_ref().and_then(playback::tag_intent),
        },
        Action::Playback(PlaybackCommand::ConfirmTracklistReplacement {
            request_id,
            replace,
        }) => {
            let mut h = s.remote.server.lock().unwrap();
            if !h
                .pending
                .get(peer)
                .is_some_and(|p| p.id == request_id && p.controller == controller)
            {
                return if replace { Err(stale) } else { Ok(None) };
            }
            let pending = h.pending.remove(peer).unwrap();
            if !replace {
                return Ok(None);
            }
            if pending.version != version || pending.until <= Instant::now() {
                return Err(stale);
            }
            confirmed = true;
            pending.request
        }
        Action::Playback(
            PlaybackCommand::Play { .. }
            | PlaybackCommand::ReadTracklistPage { .. }
            | PlaybackCommand::TogglePlayback,
        ) => return Err(AppError::Invalid("Invalid remote command".into())),
        Action::Playback(c) => s
            .read_catalog_state(|catalog| PlaybackRequest::capture(catalog, c))
            .ok_or(stale.clone())?,
    };
    match request {
        req @ PlaybackRequest::Play { .. } if upcoming && !confirmed => {
            let id = rand::random();
            s.remote.server.lock().unwrap().pending.insert(
                peer.clone(),
                Pending {
                    id,
                    controller,
                    version,
                    until: Instant::now() + Duration::from_secs(60),
                    request: req,
                },
            );
            return Ok(Some(id));
        }
        PlaybackRequest::Play {
            source,
            order,
            intent,
        } => {
            playback::play_from_view(s, source, order, intent, Some(version)).await?;
            playback::cancel_confirmation(s);
        }
        request => playback::handle(s, request).await?,
    }
    Ok(None)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tests::{create_and_join, open_networked};

    #[test]
    fn only_a_member_can_act_once_in_the_current_player_session() {
        let a = tempfile::tempdir().unwrap();
        let b = tempfile::tempdir().unwrap();
        let target = open_networked(a.path(), "Laptop");
        let controller = open_networked(b.path(), "Phone");
        let _views = create_and_join(&target, &controller);
        let (_, crate::tape::TapeState::App(state)) = target.current_session_state() else {
            panic!("expected library")
        };
        let peer = controller.device().identity.peer_id();
        let session = state.remote.session;
        let command = |session, repeat| Request::Command {
            session,
            controller: 23,
            sequence: 1,
            action: Action::Playback(PlaybackCommand::SetRepeat(repeat)),
        };
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        runtime.block_on(async {
            let outsider = PeerId("unknown".into());
            assert!(
                respond(state.clone(), outsider.clone(), Request::Summary)
                    .await
                    .is_err()
            );
            assert!(
                respond(state.clone(), outsider, command(session, Repeat::One))
                    .await
                    .is_err()
            );
            assert!(
                respond(
                    state.clone(),
                    peer.clone(),
                    command(session.wrapping_add(1), Repeat::One)
                )
                .await
                .is_err()
            );
            assert!(
                respond(state.clone(), peer.clone(), command(session, Repeat::All))
                    .await
                    .is_ok()
            );
            assert!(
                respond(state.clone(), peer, command(session, Repeat::One))
                    .await
                    .is_err()
            );
            assert_eq!(state.playback.tracklist(|t| t.repeat()).await, Repeat::All);
        });
    }
}
