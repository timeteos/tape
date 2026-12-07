//! Linux media keys and desktop playback controls via MPRIS.
use std::collections::HashMap;

use tape_app::{PlaybackCommand, PlaybackState, SYSTEM_ARTWORK_EDGE, TapeApp};
use zbus::{
    object_server::InterfaceRef,
    zvariant::{ObjectPath, Value},
};

use super::Controls;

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
    let mut views = super::Views::new(app);
    while let Some(controls) = views.next().await {
        publish(&interface, Player(controls)).await?;
    }
    Ok(())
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
            .0
            .track
            .as_ref()
            .zip(player.0.track.as_ref())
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
struct Player(Controls);

impl Player {
    fn track_path(&self) -> ObjectPath<'static> {
        self.0
            .track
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
        self.0.dispatch(PlaybackCommand::Resume);
    }
    fn pause(&self) {
        self.0.dispatch(PlaybackCommand::Pause);
    }
    fn play_pause(&self) {
        self.0.dispatch(PlaybackCommand::TogglePlayback);
    }
    fn stop(&self) {
        self.0.dispatch(PlaybackCommand::Stop);
    }
    fn next(&self) {
        self.0.next();
    }
    fn previous(&self) {
        self.0.previous();
    }
    fn open_uri(&self, _uri: &str) {}

    fn seek(&self, offset: i64) {
        if let Some(track) = &self.0.track
            && self.0.can_seek()
        {
            let position = self.position().saturating_add(offset).max(0);
            if track
                .duration_ms
                .is_some_and(|length| position > micros(length))
            {
                self.0.next();
            } else {
                self.0.seek(position as u64 / 1_000);
            }
        }
    }

    fn set_position(&self, track_id: ObjectPath<'_>, position: i64) {
        if self.0.can_seek()
            && track_id == self.track_path()
            && position >= 0
            && self
                .0
                .track
                .as_ref()
                .and_then(|track| track.duration_ms)
                .is_none_or(|length| position <= micros(length))
        {
            self.0.seek(position as u64 / 1_000);
        }
    }

    #[zbus(signal)]
    async fn seeked(
        emitter: &zbus::object_server::SignalEmitter<'_>,
        position: i64,
    ) -> zbus::Result<()>;

    #[zbus(property)]
    fn playback_status(&self) -> &'static str {
        match self.0.state() {
            PlaybackState::Playing => "Playing",
            PlaybackState::Paused => "Paused",
            PlaybackState::Stopped => "Stopped",
        }
    }

    #[zbus(property)]
    fn metadata(&self) -> HashMap<&'static str, Value<'static>> {
        let mut metadata = HashMap::from([("mpris:trackid", Value::from(self.track_path()))]);
        if let Some(track) = &self.0.track {
            metadata.insert("xesam:title", Value::from(track.title.clone()));
            metadata.insert("xesam:artist", Value::from(vec![track.artist.clone()]));
            if let Some(album) = &track.album {
                metadata.insert("xesam:album", Value::from(album.clone()));
            }
            if let Some(length) = track.duration_ms {
                metadata.insert("mpris:length", Value::from(micros(length)));
            }
            if let Some(art) = track
                .artwork
                .as_ref()
                .and_then(|artwork| artwork.path(SYSTEM_ARTWORK_EDGE))
                .and_then(|path| url::Url::from_file_path(path).ok())
            {
                metadata.insert("mpris:artUrl", Value::from(art.to_string()));
            }
        }
        metadata
    }

    #[zbus(property(emits_changed_signal = "false"))]
    fn position(&self) -> i64 {
        micros(self.0.position_ms())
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
        self.0.can_next
    }
    #[zbus(property)]
    fn can_go_previous(&self) -> bool {
        self.0.can_previous()
    }
    #[zbus(property)]
    fn can_play(&self) -> bool {
        self.0.can_play()
    }
    #[zbus(property)]
    fn can_pause(&self) -> bool {
        self.0.can_seek()
    }
    #[zbus(property)]
    fn can_seek(&self) -> bool {
        self.0.can_seek()
    }
    #[zbus(property)]
    fn can_control(&self) -> bool {
        true
    }
}

fn micros(ms: u64) -> i64 {
    ms.saturating_mul(1_000).min(i64::MAX as u64) as i64
}
