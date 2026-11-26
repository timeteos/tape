//! macOS media keys and the Now Playing widget via MediaPlayer
//! (`MPRemoteCommandCenter`, `MPNowPlayingInfoCenter`). MediaPlayer calls the
//! handlers on the main thread, where the controls are updated too.
use std::{cell::RefCell, path::PathBuf, ptr::NonNull, rc::Rc};

use block2::RcBlock;
use objc2::{AnyThread, rc::Retained, runtime::AnyObject};
use objc2_app_kit::NSImage;
use objc2_foundation::{NSMutableDictionary, NSNumber, NSSize, NSString};
use objc2_media_player::{
    MPChangePlaybackPositionCommandEvent, MPMediaItemArtwork, MPMediaItemPropertyAlbumTitle,
    MPMediaItemPropertyArtist, MPMediaItemPropertyArtwork, MPMediaItemPropertyPlaybackDuration,
    MPMediaItemPropertyTitle, MPNowPlayingInfoCenter, MPNowPlayingInfoMediaType,
    MPNowPlayingInfoPropertyElapsedPlaybackTime, MPNowPlayingInfoPropertyMediaType,
    MPNowPlayingInfoPropertyPlaybackRate, MPNowPlayingPlaybackState, MPRemoteCommand,
    MPRemoteCommandCenter, MPRemoteCommandEvent, MPRemoteCommandHandlerStatus,
};
use tape_app::{PlaybackCommand, PlaybackState, TapeApp};

use super::Controls;

pub(super) async fn run(app: TapeApp) {
    let controls = Rc::new(RefCell::new(Controls::default()));
    let mut now_playing = NowPlaying::bind(&controls);
    let mut views = super::Views::new(app);
    while let Some(next) = views.next().await {
        *controls.borrow_mut() = next;
        now_playing.publish(&controls.borrow());
    }
    now_playing.publish(&Controls::default());
}

/// The bound commands and the current artwork.
struct NowPlaying {
    targets: Vec<(Retained<MPRemoteCommand>, Retained<AnyObject>, Enabled)>,
    artwork: Option<(PathBuf, Option<Retained<MPMediaItemArtwork>>)>,
}

/// When a command is enabled; the system greys out the others.
type Enabled = fn(&Controls) -> bool;
/// Runs a command; whether it was sent.
type Action = fn(&Controls, &MPRemoteCommandEvent) -> bool;

impl NowPlaying {
    fn bind(controls: &Rc<RefCell<Controls>>) -> Self {
        // SAFETY: the shared command center and its commands may be used from
        // the main thread, where this runs.
        let center = unsafe { MPRemoteCommandCenter::sharedCommandCenter() };
        let commands: [(Retained<MPRemoteCommand>, Enabled, Action); 7] = unsafe {
            [
                (center.playCommand(), Controls::can_play, |c, _| {
                    c.dispatch(PlaybackCommand::Resume)
                }),
                (center.pauseCommand(), Controls::can_seek, |c, _| {
                    c.dispatch(PlaybackCommand::Pause)
                }),
                (
                    center.togglePlayPauseCommand(),
                    Controls::can_play,
                    |c, _| c.dispatch(PlaybackCommand::TogglePlayback),
                ),
                (center.stopCommand(), Controls::can_seek, |c, _| {
                    c.dispatch(PlaybackCommand::Stop)
                }),
                (center.nextTrackCommand(), |c| c.can_next, |c, _| c.next()),
                (
                    center.previousTrackCommand(),
                    Controls::can_previous,
                    |c, _| c.previous(),
                ),
                (
                    Retained::into_super(center.changePlaybackPositionCommand()),
                    Controls::can_seek,
                    seek,
                ),
            ]
        };
        let targets = commands
            .into_iter()
            .map(|(command, enabled, action)| {
                let controls = controls.clone();
                let handler = RcBlock::new(move |event: NonNull<MPRemoteCommandEvent>| {
                    // SAFETY: MediaPlayer passes a valid event for the call.
                    let event = unsafe { event.as_ref() };
                    if action(&controls.borrow(), event) {
                        MPRemoteCommandHandlerStatus::Success
                    } else {
                        MPRemoteCommandHandlerStatus::CommandFailed
                    }
                });
                // SAFETY: the handler returns a status, as MediaPlayer expects.
                let target = unsafe { command.addTargetWithHandler(&handler) };
                (command, target, enabled)
            })
            .collect();
        Self {
            targets,
            artwork: None,
        }
    }

    fn publish(&mut self, controls: &Controls) {
        for (command, _, enabled) in &self.targets {
            unsafe { command.setEnabled(enabled(controls)) };
        }
        let center = unsafe { MPNowPlayingInfoCenter::defaultCenter() };
        // macOS sends the media keys to the app that says it is playing.
        let state = match controls.state() {
            PlaybackState::Playing => MPNowPlayingPlaybackState::Playing,
            PlaybackState::Paused => MPNowPlayingPlaybackState::Paused,
            PlaybackState::Stopped => MPNowPlayingPlaybackState::Stopped,
        };
        let Some(track) = &controls.track else {
            self.artwork = None;
            unsafe {
                center.setNowPlayingInfo(None);
                center.setPlaybackState(state);
            }
            return;
        };
        let info = NSMutableDictionary::<NSString, AnyObject>::new();
        let insert = |key: &NSString, value: &AnyObject| info.insert(key, value);
        unsafe {
            insert(
                MPNowPlayingInfoPropertyMediaType,
                &NSNumber::new_usize(MPNowPlayingInfoMediaType::Audio.0),
            );
            insert(MPMediaItemPropertyTitle, &NSString::from_str(&track.title));
            insert(
                MPMediaItemPropertyArtist,
                &NSString::from_str(&track.artist),
            );
            if let Some(album) = &track.album {
                insert(MPMediaItemPropertyAlbumTitle, &NSString::from_str(album));
            }
            if let Some(length) = track.duration_ms {
                insert(MPMediaItemPropertyPlaybackDuration, &seconds(length));
            }
            insert(
                MPNowPlayingInfoPropertyElapsedPlaybackTime,
                &seconds(controls.position_ms()),
            );
            // The system moves the elapsed time on at this rate.
            let moving = track.state == PlaybackState::Playing && track.position.moving;
            insert(
                MPNowPlayingInfoPropertyPlaybackRate,
                &NSNumber::new_f64(if moving { 1.0 } else { 0.0 }),
            );
            if let Some(artwork) = self.artwork(track.artwork_path.as_ref()) {
                insert(MPMediaItemPropertyArtwork, artwork);
            }
            center.setNowPlayingInfo(Some(&info));
            center.setPlaybackState(state);
        }
    }

    /// The artwork for `path`, loaded once per track.
    fn artwork(&mut self, path: Option<&PathBuf>) -> Option<&MPMediaItemArtwork> {
        let Some(path) = path else {
            self.artwork = None;
            return None;
        };
        if self
            .artwork
            .as_ref()
            .is_none_or(|(loaded, _)| loaded != path)
        {
            self.artwork = Some((path.clone(), load_artwork(path)));
        }
        self.artwork.as_ref()?.1.as_deref()
    }
}

impl Drop for NowPlaying {
    fn drop(&mut self) {
        for (command, target, _) in &self.targets {
            unsafe {
                command.removeTarget(Some(target));
                command.setEnabled(false);
            }
        }
    }
}

fn seek(controls: &Controls, event: &MPRemoteCommandEvent) -> bool {
    let Some(event) = event.downcast_ref::<MPChangePlaybackPositionCommandEvent>() else {
        return false;
    };
    let seconds = unsafe { event.positionTime() };
    seconds.is_finite() && controls.seek((seconds.max(0.0) * 1_000.0) as u64)
}

fn load_artwork(path: &std::path::Path) -> Option<Retained<MPMediaItemArtwork>> {
    let image =
        NSImage::initWithContentsOfFile(NSImage::alloc(), &NSString::from_str(path.to_str()?))?;
    let size = image.size();
    let handler = RcBlock::new(move |_: NSSize| NonNull::from(&*image));
    // SAFETY: the handler keeps the image alive and returns it.
    Some(unsafe {
        MPMediaItemArtwork::initWithBoundsSize_requestHandler(
            MPMediaItemArtwork::alloc(),
            size,
            &handler,
        )
    })
}

fn seconds(ms: u64) -> Retained<NSNumber> {
    NSNumber::new_f64(ms as f64 / 1_000.0)
}
