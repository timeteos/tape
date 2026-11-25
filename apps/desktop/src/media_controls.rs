//! Linux media keys and desktop playback controls via MPRIS.
use std::collections::HashMap;

use tape_app::{
    AppCommand, CommandSender, PlaybackCommand, PlaybackState, PlayerViewModel, StateView, TapeApp,
    TracklistViewModel,
};
use zbus::{
    object_server::InterfaceRef,
    zvariant::{ObjectPath, Value},
};

const PATH: &str = "/org/mpris/MediaPlayer2";
const PLAYER_INTERFACE: &str = "org.mpris.MediaPlayer2.Player";

pub(super) async fn run(app: TapeApp) {
    if let Err(error) = serve(app).await {
        log::warn!("desktop media controls unavailable: {error}");
    }
}

async fn serve(app: TapeApp) -> zbus::Result<()> {
    let connection = zbus::connection::Builder::session()?
        .name(format!(
            "org.mpris.MediaPlayer2.tape.instance{}",
            std::process::id()
        ))?
        .serve_at(PATH, MediaPlayer)?
        .serve_at(PATH, Player::default())?
        .build()
        .await?;
    let interface = connection
        .object_server()
        .interface::<_, Player>(PATH)
        .await?;
    let mut sessions = app.watch_session();
    loop {
        sessions.borrow_and_update();
        if let StateView::App(session) = app.view_state() {
            let mut player = session.views.player.updates;
            let mut queue = session.views.tracklist.updates;
            loop {
                let snapshot = Player {
                    commands: Some(session.commands.clone()),
                    track: player.borrow_and_update().clone(),
                    can_next: can_next(&queue.borrow_and_update()),
                };
                publish(&interface, snapshot).await?;
                let view_updated = tokio::select! {
                    result = sessions.changed() => {
                        if result.is_err() {
                            return Ok(());
                        }
                        break;
                    }
                    result = player.changed() => result.is_ok(),
                    result = queue.changed() => result.is_ok(),
                };
                if !view_updated {
                    if sessions.changed().await.is_err() {
                        return Ok(());
                    }
                    break;
                }
            }
        } else {
            publish(&interface, Player::default()).await?;
            if sessions.changed().await.is_err() {
                return Ok(());
            }
        }
    }
}

fn can_next(queue: &TracklistViewModel) -> bool {
    queue.added_count > 0 || queue.head.is_some_and(|head| head + 1 < queue.total_count)
}

async fn publish(interface: &InterfaceRef<Player>, next: Player) -> zbus::Result<()> {
    let (changed, seeked) = {
        let mut player = interface.get_mut().await;
        let previous = std::mem::replace(&mut *player, next);
        let mut changed = HashMap::new();
        for (key, before, after) in [
            ("CanPlay", previous.can_play(), player.can_play()),
            ("CanPause", previous.can_pause(), player.can_pause()),
            ("CanSeek", previous.can_seek(), player.can_seek()),
            ("CanGoNext", previous.can_go_next(), player.can_go_next()),
            (
                "CanGoPrevious",
                previous.can_go_previous(),
                player.can_go_previous(),
            ),
        ] {
            if before != after {
                changed.insert(key, Value::from(after));
            }
        }
        if previous.playback_status() != player.playback_status() {
            changed.insert("PlaybackStatus", Value::from(player.playback_status()));
        }
        let metadata = player.metadata();
        if previous.metadata() != metadata {
            changed.insert("Metadata", Value::from(metadata));
        }
        let seeked = previous
            .track
            .as_ref()
            .zip(player.track.as_ref())
            .filter(|(old, new)| {
                let expected = old.position.ms.saturating_add(if old.position.moving {
                    new.position
                        .at
                        .saturating_duration_since(old.position.at)
                        .as_millis() as u64
                } else {
                    0
                });
                old.version == new.version
                    && old.position != new.position
                    && expected.abs_diff(new.position.ms) > 100
            })
            .map(|_| player.position());
        (changed, seeked)
    };

    if !changed.is_empty() {
        interface
            .signal_emitter()
            .emit(
                "org.freedesktop.DBus.Properties",
                "PropertiesChanged",
                &(PLAYER_INTERFACE, changed, Vec::<&str>::new()),
            )
            .await?;
    }
    if let Some(position) = seeked {
        Player::seeked(interface.signal_emitter(), position).await?;
    }
    Ok(())
}

struct MediaPlayer;

#[zbus::interface(name = "org.mpris.MediaPlayer2")]
impl MediaPlayer {
    fn raise(&self) {}
    fn quit(&self) {}

    #[zbus(property)]
    fn can_quit(&self) -> bool {
        false
    }
    #[zbus(property)]
    fn can_raise(&self) -> bool {
        false
    }
    #[zbus(property)]
    fn has_track_list(&self) -> bool {
        false
    }
    #[zbus(property)]
    fn identity(&self) -> &str {
        "Tape"
    }
    #[zbus(property)]
    fn desktop_entry(&self) -> &str {
        crate::DESKTOP_APP_ID
    }
    #[zbus(property)]
    fn supported_uri_schemes(&self) -> Vec<&str> {
        Vec::new()
    }
    #[zbus(property)]
    fn supported_mime_types(&self) -> Vec<&str> {
        Vec::new()
    }
}

#[derive(Default)]
struct Player {
    commands: Option<CommandSender<AppCommand>>,
    track: Option<PlayerViewModel>,
    can_next: bool,
}

impl Player {
    fn dispatch(&self, command: PlaybackCommand) {
        if let Some(sender) = &self.commands
            && let Err(error) = sender.dispatch(AppCommand::Playback(command))
        {
            log::debug!("desktop media command: {error}");
        }
    }

    fn track_path(&self) -> ObjectPath<'static> {
        self.track
            .as_ref()
            .filter(|track| track.track_id.is_some())
            .map(|track| {
                ObjectPath::try_from(format!("/com/timo_obrecht/tape/track/{}", track.version))
                    .expect("decimal version is a valid D-Bus path component")
            })
            .unwrap_or_else(|| {
                ObjectPath::from_static_str_unchecked("/org/mpris/MediaPlayer2/TrackList/NoTrack")
            })
    }
}

#[zbus::interface(name = "org.mpris.MediaPlayer2.Player")]
impl Player {
    fn play(&self) {
        self.dispatch(PlaybackCommand::Resume);
    }
    fn pause(&self) {
        self.dispatch(PlaybackCommand::Pause);
    }
    fn play_pause(&self) {
        self.dispatch(PlaybackCommand::TogglePlayback);
    }
    fn stop(&self) {
        self.dispatch(PlaybackCommand::Stop);
    }
    fn next(&self) {
        if self.can_go_next() {
            self.dispatch(PlaybackCommand::Skip);
        }
    }
    fn previous(&self) {
        if self.can_go_previous() {
            self.dispatch(PlaybackCommand::Previous);
        }
    }
    fn open_uri(&self, _uri: &str) {}

    fn seek(&self, offset: i64) {
        if let Some(track) = &self.track
            && self.can_seek()
        {
            let position = self.position().saturating_add(offset).max(0);
            if track
                .duration_ms
                .is_some_and(|length| position > micros(length))
            {
                self.next();
            } else {
                self.dispatch(PlaybackCommand::Seek {
                    version: track.version,
                    position_ms: position as u64 / 1_000,
                });
            }
        }
    }

    fn set_position(&self, track_id: ObjectPath<'_>, position: i64) {
        if let Some(track) = &self.track
            && self.can_seek()
            && track_id == self.track_path()
            && position >= 0
            && track
                .duration_ms
                .is_none_or(|length| position <= micros(length))
        {
            self.dispatch(PlaybackCommand::Seek {
                version: track.version,
                position_ms: position as u64 / 1_000,
            });
        }
    }

    #[zbus(signal)]
    async fn seeked(
        emitter: &zbus::object_server::SignalEmitter<'_>,
        position: i64,
    ) -> zbus::Result<()>;

    #[zbus(property)]
    fn playback_status(&self) -> &'static str {
        match self.track.as_ref().map(|track| track.state) {
            Some(PlaybackState::Playing) => "Playing",
            Some(PlaybackState::Paused) => "Paused",
            _ => "Stopped",
        }
    }

    #[zbus(property)]
    fn metadata(&self) -> HashMap<&'static str, Value<'static>> {
        let mut metadata = HashMap::from([("mpris:trackid", Value::from(self.track_path()))]);
        if let Some(track) = &self.track {
            metadata.insert("xesam:title", Value::from(track.title.clone()));
            metadata.insert("xesam:artist", Value::from(vec![track.artist.clone()]));
            if let Some(album) = &track.album {
                metadata.insert("xesam:album", Value::from(album.clone()));
            }
            if let Some(length) = track.duration_ms {
                metadata.insert("mpris:length", Value::from(micros(length)));
            }
            if let Some(art) = track
                .artwork_path
                .as_ref()
                .and_then(|path| url::Url::from_file_path(path).ok())
            {
                metadata.insert("mpris:artUrl", Value::from(art.to_string()));
            }
        }
        metadata
    }

    #[zbus(property(emits_changed_signal = "false"))]
    fn position(&self) -> i64 {
        self.track.as_ref().map_or(0, |track| {
            micros(
                track
                    .position
                    .now()
                    .min(track.duration_ms.unwrap_or(u64::MAX)),
            )
        })
    }

    #[zbus(property)]
    fn rate(&self) -> f64 {
        1.0
    }
    #[zbus(property)]
    fn minimum_rate(&self) -> f64 {
        1.0
    }
    #[zbus(property)]
    fn maximum_rate(&self) -> f64 {
        1.0
    }
    #[zbus(property)]
    fn can_go_next(&self) -> bool {
        self.can_next
    }
    #[zbus(property)]
    fn can_go_previous(&self) -> bool {
        self.can_play()
    }
    #[zbus(property)]
    fn can_play(&self) -> bool {
        self.track.is_some()
    }
    #[zbus(property)]
    fn can_pause(&self) -> bool {
        self.can_seek()
    }
    #[zbus(property)]
    fn can_seek(&self) -> bool {
        self.playback_status() != "Stopped"
    }
    #[zbus(property)]
    fn can_control(&self) -> bool {
        true
    }
}

fn micros(ms: u64) -> i64 {
    ms.saturating_mul(1_000).min(i64::MAX as u64) as i64
}
