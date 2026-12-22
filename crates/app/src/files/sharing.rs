//! One foreground share per library session. No membership credentials or
//! catalog records are exchanged. See ADR 0019.
mod wire;

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use crate::files::importer::{ExportArtist, ExportPlaylist, ExportTags};
use crate::{AppResult, ExportScope, TapeApp, state::app::AppState};
use tape_network::{Network, Protocol};
use tape_rendezvous::{Code, Notice, Operation, Rendezvous};
use tokio::sync::watch;

const SHARE: Operation = Operation(true);
const CHECK: Protocol = Protocol("tape.sharing.library/0");

#[derive(Debug)]
pub enum ShareCommand {
    Send(ExportScope),
    Receive(String),
    Accept,
    Decline,
    /// Stop sharing, or clear how it ended.
    Close,
}

/// The music shared, for display on both devices.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ShareOffer {
    pub title: String,
    pub subtitle: Option<String>,
    /// A picture there as long as the music is offered or moving.
    pub cover: Option<PathBuf>,
    pub tracks: u32,
    pub bytes: u64,
}

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub enum ShareView {
    Preparing,
    Inviting {
        code: String,
        qr: Vec<Vec<bool>>,
        offer: ShareOffer,
        /// The tracks left out: their files are not on this device.
        missing: u32,
        /// Why some devices cannot receive it yet, and what to do about it.
        limit: Option<String>,
    },
    /// `direct` when a device leaves its Wi-Fi network for the other's.
    Connecting {
        direct: bool,
    },
    Preview {
        sender: String,
        offer: ShareOffer,
    },
    /// `done`: bytes, out of the offer's.
    Transferring {
        done: u64,
        offer: ShareOffer,
    },
    /// `skipped`: the tracks that could not be exported or imported.
    Sent {
        skipped: usize,
    },
    Received {
        skipped: usize,
    },
    SameLibrary,
    Declined,
    Failed(String),
}

#[derive(Default)]
pub(crate) struct Sharing(Mutex<Option<Active>>);

struct Active {
    decision: watch::Sender<Option<bool>>,
}

struct Job {
    state: AppState,
    scratch: PathBuf,
    decision: watch::Receiver<Option<bool>>,
    rendezvous: Rendezvous,
}

pub(crate) fn handle(app: &TapeApp, state: &AppState, command: ShareCommand) -> AppResult<()> {
    use ShareCommand::*;
    let mut active = state.sharing.0.lock().unwrap();
    match command {
        Close => {
            active.take();
            state.update_status(|s| s.share = None);
        }
        Accept | Decline => {
            if let Some(Active { decision: tx }) = active.as_ref()
                && matches!(state.status().share, Some(ShareView::Preview { .. }))
            {
                tx.send_if_modified(|decision| {
                    if decision.is_some() {
                        return false;
                    }
                    *decision = Some(matches!(command, Accept));
                    true
                });
            }
        }
        Send(_) | Receive(_) => {
            if active.is_some() {
                return Ok(());
            }
            let (tx, decision) = watch::channel(None);
            *active = Some(Active { decision: tx });
            let mut closed = decision.clone();
            let job = Job {
                state: state.clone(),
                scratch: app.inner.config.import_scratch(),
                decision,
                rendezvous: Rendezvous::new(app.inner.services.native_links.clone()),
            };
            state.update_status(|s| {
                s.share = Some(if matches!(command, Send(_)) {
                    ShareView::Preparing
                } else {
                    ShareView::Connecting { direct: false }
                })
            });
            state.spawn_session_task(&app.inner.runtime, async move {
                let work = async {
                    match command {
                        Send(scope) => job.send(scope).await,
                        Receive(code) => job.receive(&code).await,
                        _ => unreachable!(),
                    }
                };
                tokio::select! {
                    biased;
                    _ = closed.wait_for(|_| false) => {},
                    result = work => job.finish(result.unwrap_or_else(ShareView::Failed)),
                }
            });
        }
    }
    Ok(())
}

impl Job {
    // Cancellation drops the sender while holding this same lock. A detached
    // worker must never overwrite a later share or import into a new session.
    fn show(&self, view: ShareView) {
        let _active = self.state.sharing.0.lock().unwrap();
        if self.decision.has_changed().is_ok() {
            self.state.update_status(|s| s.share = Some(view));
        }
    }

    fn finish(&self, view: ShareView) {
        let mut active = self.state.sharing.0.lock().unwrap();
        if self.decision.has_changed().is_ok() {
            active.take();
            self.state.update_status(|s| s.share = Some(view));
        }
    }

    fn progress(&self, offer: ShareOffer) -> impl Fn(u64) + '_ {
        move |done| {
            // Its size is close to what is sent, not equal.
            let done = done.min(offer.bytes);
            let offer = offer.clone();
            self.show(ShareView::Transferring { done, offer });
        }
    }

    /// The title, the line under it and the picture of what `scope` shares.
    /// `tracks`: those on this device, at least one.
    async fn describe(
        &self,
        scope: &ExportScope,
        tracks: &[ExportTags],
        playlists: &[ExportPlaylist],
        artists: &[ExportArtist],
    ) -> Result<(String, Option<String>, Option<PathBuf>), String> {
        let first = &tracks[0];
        let cover = || tracks.iter().find_map(|tags| tags.cover.clone());
        Ok(match (scope, playlists) {
            (ExportScope::Tag(_), [tag, ..]) => {
                (tag.name.clone(), None, tag.image.clone().or_else(cover))
            }
            (ExportScope::Albums(ids), _) if ids.len() == 1 && first.album.is_some() => {
                let artist = first.album_artist.clone();
                let artist = artist.unwrap_or_else(|| first.artists.display());
                (
                    first.album.clone().unwrap_or_default(),
                    Some(artist),
                    cover(),
                )
            }
            (ExportScope::Artists(ids), _) if ids.len() == 1 => {
                let artist = self.state.library.catalog.artist(&ids[0]).await;
                let name = artist.map_err(message)?.map(|artist| artist.name);
                let photo = artists.iter().find_map(|artist| artist.image.clone());
                (name.unwrap_or_default(), None, photo.or_else(cover))
            }
            _ => {
                let rest = match tracks.len() - 1 {
                    0 => first.artists.display(),
                    more => format!("and {more} more"),
                };
                (first.title.clone(), Some(rest), cover())
            }
        })
    }

    async fn send(&self, scope: ExportScope) -> Result<ShareView, String> {
        let importer = self
            .state
            .decoder
            .get()
            .cloned()
            .ok_or("Export is unavailable")?;
        let (tracks, playlists, artists, _) =
            super::export::snapshot_scope(&self.state, scope.clone(), false)
                .await
                .map_err(message)?;
        let selected = tracks.len();
        let (audio, tags): (Vec<_>, Vec<_>) = tracks
            .into_iter()
            .filter_map(|track| Some((track.audio?, track.tags)))
            .unzip();
        if audio.is_empty() {
            return Err("Download tracks to this device before sharing them".into());
        }
        let missing = (selected - audio.len()) as u32;
        let (title, subtitle, picture) = self.describe(&scope, &tags, &playlists, &artists).await?;
        let sender = self.state.device.name.current();
        let scratch = self.scratch.clone();
        let (export, offer) = tokio::task::spawn_blocking(move || {
            let size = |path: &Path| std::fs::metadata(path).map_or(0, |meta| meta.len());
            let sizes: Vec<_> = audio
                .iter()
                .zip(&tags)
                .map(|(audio, tags)| size(audio) + tags.cover.as_deref().map_or(0, size))
                .collect();
            let tag = playlists.into_iter().next().map(|tag| wire::Tag {
                name: tag.name,
                description: tag.description,
                image: tag.image,
            });
            let folder = tempfile::tempdir_in(scratch).map_err(message)?;
            let make = move |index: usize, folder: &Path| {
                importer
                    .export_track(&audio[index], folder, &format!("{index:05}"), &tags[index])
                    .map_err(message)
            };
            let picture = picture.and_then(|path| {
                super::images::offered(&path)
                    .inspect_err(|error| log::warn!("sharing without a picture: {error}"))
                    .ok()
            });
            let about = wire::About::new(&sender, &title, subtitle.as_deref(), picture);
            let path = folder.path().to_owned();
            let export = wire::Export::new(&about, &sizes, tag, folder, Arc::new(make))?;
            let offer = offer(&about, export.tracks(), export.bytes(), &path)?;
            Ok::<_, String>((export, offer))
        })
        .await
        .map_err(message)??;
        let invitation = self.rendezvous.invite(SHARE);
        let code = invitation.code().display();
        let qr = qr_matrix(&invitation.code().text())?;
        let inviting = |limit| ShareView::Inviting {
            code: code.clone(),
            qr: qr.clone(),
            offer: offer.clone(),
            missing,
            limit,
        };
        self.show(inviting(None));
        let (session, mut check) = invitation
            .accept_with(
                |notice| {
                    self.show(match notice {
                        Notice::Joining => ShareView::Connecting { direct: true },
                        Notice::Limited(reason) => inviting(reason),
                    })
                },
                |net| net.listen(CHECK),
            )
            .await
            .map_err(message)?;
        let request = tokio::time::timeout(Duration::from_secs(30), check.recv())
            .await
            .map_err(message)?
            .ok_or("Device disconnected")?;
        if request.payload().len() != 32 {
            return Err("Invalid library check".into());
        }
        if request.payload() == self.library_marker(&session.peer.0) {
            request.respond(vec![1]);
            return Ok(ShareView::SameLibrary);
        }
        let requests = session.network.listen(wire::PROTOCOL);
        request.respond(vec![0]);
        let served = export
            .serve(session, requests, self.progress(offer.clone()))
            .await?;
        Ok(match served {
            wire::Served::Sent { skipped } => ShareView::Sent { skipped },
            wire::Served::Declined => ShareView::Declined,
        })
    }

    // Scope the comparison to this connection. The other library never sees
    // a stable identifier and this result grants no membership privileges.
    fn library_marker(&self, guest: &str) -> [u8; 32] {
        let mut hash = blake3::Hasher::new();
        hash.update(guest.as_bytes());
        hash.update(self.state.library.info.library_id.0.as_bytes());
        *hash.finalize().as_bytes()
    }

    async fn receive(&self, code: &str) -> Result<ShareView, String> {
        if !self.state.status().can_import {
            return Err("Import is unavailable".into());
        }
        let code = Code::parse(code).map_err(message)?;
        if code.operation() != SHARE {
            return Err("Expected a music sharing code".into());
        }
        let session = self
            .rendezvous
            .connect(&code, |transport| {
                let direct = transport.leaves_wifi();
                self.show(ShareView::Connecting { direct });
            })
            .await
            .map_err(message)?;
        let marker = self.library_marker(&session.network.local_peer().0);
        match session
            .network
            .request(&session.peer, CHECK, marker.to_vec())
            .await
            .map_err(wire::lost)?
            .as_slice()
        {
            [1] => return Ok(ShareView::SameLibrary),
            [0] => {}
            _ => return Err("Invalid library check".into()),
        }
        let mut peers = session.network.peers();
        let download = wire::Download::preview(session).await?;
        let folder = tempfile::tempdir_in(&self.scratch).map_err(message)?;
        let tracks = download.tracks as u32;
        let offer = offer(&download.about, tracks, download.bytes, folder.path())?;
        let mut decision = self.decision.clone();
        self.show(ShareView::Preview {
            sender: download.about.sender.clone(),
            offer: offer.clone(),
        });
        let accept = tokio::select! {
            result = decision.wait_for(Option::is_some) => result.ok().and_then(|v| *v).unwrap_or(false),
            _ = peers.wait_for(|p| p.is_empty()) => return Err("Device disconnected".into()),
        };
        if !accept {
            download.decline().await?;
            return Ok(ShareView::Declined);
        }
        if fs4::available_space(&self.scratch).map_err(message)? < download.space() {
            return Err("Not enough space to receive and import these tracks".into());
        }
        let progress = self.progress(offer);
        progress(0);
        let path = folder.path().to_owned();
        let import =
            super::imports::receive(&self.state, folder, download.tracks).map_err(message)?;
        const STOPPED: &str = "The import was stopped";
        // Its turn may come after another import.
        tokio::select! {
            started = import.started => started.map_err(|_| STOPPED)?,
            _ = peers.wait_for(|p| p.is_empty()) => return Err("Device disconnected".into()),
        }
        let received = download.receive(&path, import.files, progress).await;
        // Cut short or not, what arrived is imported.
        let ended = import.ended.await;
        let skipped = received.map_err(|error| match ended.as_ref().map_or(0, |e| e.kept) {
            0 => error,
            1 => format!("{error}. One track received before is in your library."),
            n => format!("{error}. {n} tracks received before are in your library."),
        })?;
        Ok(ShareView::Received {
            skipped: skipped + ended.map_err(|_| STOPPED)?.failed,
        })
    }
}

/// For this device's screen, with the cover in a file of `folder`.
fn offer(
    about: &wire::About,
    tracks: u32,
    bytes: u64,
    folder: &Path,
) -> Result<ShareOffer, String> {
    let cover = match &about.cover {
        Some(jpeg) => {
            let path = folder.join("offered-cover.jpg");
            std::fs::write(&path, jpeg).map_err(message)?;
            Some(path)
        }
        None => None,
    };
    Ok(ShareOffer {
        title: about.title.clone(),
        subtitle: about.subtitle.clone(),
        cover,
        tracks,
        bytes,
    })
}

fn message(err: impl std::fmt::Display) -> String {
    err.to_string()
}

/// QR modules for an invitation, without a quiet border.
fn qr_matrix(code: &str) -> Result<Vec<Vec<bool>>, String> {
    let qr = qrcode::QrCode::new(code).map_err(message)?;
    let n = qr.width();
    Ok((0..n)
        .map(|y| (0..n).map(|x| qr[(x, y)] == qrcode::Color::Dark).collect())
        .collect())
}
