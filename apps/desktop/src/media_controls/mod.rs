//! The system's media controls: media keys, headsets and the desktop's playback
//! widget. Every platform watches the same player view model and sends the
//! same playback commands; only the system API differs (MPRIS on Linux,
//! MediaPlayer on macOS, SMTC on Windows).
#[cfg(target_os = "linux")]
mod mpris;
#[cfg(target_os = "macos")]
mod now_playing;
#[cfg(target_os = "windows")]
mod windows;

use gpui::App;
use tape_app::{
    AppCommand, CommandSender, PlaybackCommand, PlaybackState, PlayerViewModel, Session, StateView,
    TapeApp, TracklistViewModel,
};
use tokio::sync::watch;

#[cfg(any(target_os = "linux", target_os = "macos"))]
pub(super) fn start(app: TapeApp, cx: &mut App) {
    #[cfg(target_os = "linux")]
    cx.background_executor().spawn(mpris::run(app)).detach();
    // MediaPlayer is used from the main thread.
    #[cfg(target_os = "macos")]
    cx.foreground_executor()
        .spawn(now_playing::run(app))
        .detach();
}

#[cfg(target_os = "windows")]
pub(super) fn start_windows(
    app: TapeApp,
    window: &gpui::Window,
    cx: &App,
) -> Option<gpui::Task<()>> {
    match windows::MediaControls::bind(window) {
        Ok(controls) => {
            log::debug!("bound Windows media controls");
            Some(cx.foreground_executor().spawn(controls.run(app)))
        }
        Err(error) => {
            log::warn!("Windows media controls unavailable: {error}");
            None
        }
    }
}

/// What the system's controls show and may do.
#[derive(Default)]
struct Controls {
    commands: Option<CommandSender<AppCommand>>,
    track: Option<PlayerViewModel>,
    can_next: bool,
}

impl Controls {
    /// Whether the command was sent.
    fn dispatch(&self, command: PlaybackCommand) -> bool {
        let Some(sender) = &self.commands else {
            return false;
        };
        if let Err(error) = sender.dispatch(AppCommand::LocalPlayback(command)) {
            log::debug!("desktop media command: {error}");
            return false;
        }
        true
    }

    fn next(&self) -> bool {
        self.can_next && self.dispatch(PlaybackCommand::Skip)
    }

    /// Seeks within the track the controls show.
    fn seek(&self, position_ms: u64) -> bool {
        self.track.as_ref().is_some_and(|track| {
            self.can_seek()
                && self.dispatch(PlaybackCommand::Seek {
                    version: track.version,
                    position_ms,
                })
        })
    }

    fn previous(&self) -> bool {
        self.can_previous() && self.dispatch(PlaybackCommand::Previous)
    }

    fn state(&self) -> PlaybackState {
        self.track
            .as_ref()
            .map_or(PlaybackState::Stopped, |track| track.state)
    }

    fn can_play(&self) -> bool {
        self.track.is_some()
    }

    fn can_previous(&self) -> bool {
        self.can_play()
    }

    /// Pause and seek need a loaded track.
    fn can_seek(&self) -> bool {
        self.state() != PlaybackState::Stopped
    }

    /// The current position in milliseconds, within the track.
    fn position_ms(&self) -> u64 {
        self.track.as_ref().map_or(0, |track| {
            track
                .position
                .now()
                .min(track.duration_ms.unwrap_or(u64::MAX))
        })
    }
}

/// The player and queue views of the current session, followed across
/// sessions until the app closes.
struct Views {
    app: TapeApp,
    sessions: watch::Receiver<Session>,
    session: Option<SessionViews>,
    fresh: bool,
}

struct SessionViews {
    commands: CommandSender<AppCommand>,
    player: watch::Receiver<Option<PlayerViewModel>>,
    queue: watch::Receiver<TracklistViewModel>,
}

impl Views {
    fn new(app: TapeApp) -> Self {
        let sessions = app.watch_session();
        let mut views = Self {
            app,
            sessions,
            session: None,
            fresh: true,
        };
        views.load();
        views
    }

    /// The current controls, then the controls after each change. `None` only
    /// if the app's session channel closes, which it does not while `app` lives.
    async fn next(&mut self) -> Option<Controls> {
        if !std::mem::take(&mut self.fresh) && self.wait().await? {
            self.load();
        }
        Some(match &mut self.session {
            Some(views) => Controls {
                commands: Some(views.commands.clone()),
                track: views.player.borrow_and_update().clone(),
                can_next: can_next(&views.queue.borrow_and_update()),
            },
            None => Controls::default(),
        })
    }

    /// Waits for a change; whether the session must be read again.
    async fn wait(&mut self) -> Option<bool> {
        let Some(views) = &mut self.session else {
            self.sessions.changed().await.ok()?;
            return Some(true);
        };
        let views_open = tokio::select! {
            result = self.sessions.changed() => {
                result.ok()?;
                return Some(true);
            }
            result = views.player.changed() => result.is_ok(),
            result = views.queue.changed() => result.is_ok(),
        };
        if !views_open {
            self.sessions.changed().await.ok()?;
        }
        Some(!views_open)
    }

    fn load(&mut self) {
        self.sessions.borrow_and_update();
        self.session = match self.app.view_state() {
            StateView::App(session) => Some(SessionViews {
                commands: session.commands,
                player: session.views.player.updates,
                queue: session.views.tracklist.updates,
            }),
            _ => None,
        };
    }
}

fn can_next(queue: &TracklistViewModel) -> bool {
    queue.total_count > 0
        && (queue.repeat == tape_app::Repeat::All
            || queue.head.is_none_or(|head| head + 1 < queue.total_count))
}
