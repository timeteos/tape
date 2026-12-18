use std::sync::{Arc, Mutex, PoisonError};

use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use tape_app::{PlaybackCommand, PlaybackState, TapeApp};
use windows::{
    Foundation::{TimeSpan, TypedEventHandler},
    Media::{
        MediaPlaybackStatus, MediaPlaybackType, PlaybackPositionChangeRequestedEventArgs,
        SystemMediaTransportControls, SystemMediaTransportControlsButton,
        SystemMediaTransportControlsButtonPressedEventArgs,
        SystemMediaTransportControlsTimelineProperties,
    },
    Win32::{Foundation::HWND, System::WinRT::ISystemMediaTransportControlsInterop},
    core::{HSTRING, factory},
};

use super::{Controls, Views};

pub(super) struct MediaControls {
    system: SystemMediaTransportControls,
    button_token: i64,
    seek_token: i64,
    controls: Arc<Mutex<Controls>>,
}

impl MediaControls {
    pub(super) fn bind(window: &gpui::Window) -> Result<Self, Box<dyn std::error::Error>> {
        let handle = HasWindowHandle::window_handle(window)
            .map_err(|error| format!("unable to get the Win32 window handle: {error}"))?;
        let RawWindowHandle::Win32(handle) = handle.as_raw() else {
            return Err("expected a Win32 window".into());
        };
        let interop =
            factory::<SystemMediaTransportControls, ISystemMediaTransportControlsInterop>()?;
        // SAFETY: GPUI owns the live HWND for the duration of this call.
        let system: SystemMediaTransportControls =
            unsafe { interop.GetForWindow(HWND(handle.hwnd.get() as _)) }?;
        system.SetIsEnabled(false)?;
        let controls = Arc::new(Mutex::new(Controls::default()));
        let current = controls.clone();
        let button_token = system.ButtonPressed(&TypedEventHandler::<
            SystemMediaTransportControls,
            SystemMediaTransportControlsButtonPressedEventArgs,
        >::new(move |_, args| {
            let Some(args) = args.as_ref() else {
                return Ok(());
            };
            let controls = current.lock().unwrap_or_else(PoisonError::into_inner);
            match args.Button()? {
                SystemMediaTransportControlsButton::Play if controls.can_play() => {
                    controls.dispatch(PlaybackCommand::Resume);
                }
                SystemMediaTransportControlsButton::Pause if controls.can_seek() => {
                    controls.dispatch(PlaybackCommand::Pause);
                }
                SystemMediaTransportControlsButton::Stop if controls.can_seek() => {
                    controls.dispatch(PlaybackCommand::Stop);
                }
                SystemMediaTransportControlsButton::Next => {
                    controls.next();
                }
                SystemMediaTransportControlsButton::Previous => {
                    controls.previous();
                }
                _ => {}
            }
            Ok(())
        }))?;
        let current = controls.clone();
        let seek_token = system.PlaybackPositionChangeRequested(&TypedEventHandler::<
            SystemMediaTransportControls,
            PlaybackPositionChangeRequestedEventArgs,
        >::new(move |_, args| {
            if let Some(args) = args.as_ref() {
                let position = args.RequestedPlaybackPosition()?.Duration.max(0) as u64;
                let controls = current.lock().unwrap_or_else(PoisonError::into_inner);
                controls.seek(position / 10_000);
            }
            Ok(())
        }));
        let seek_token = seek_token.inspect_err(|_| {
            let _ = system.RemoveButtonPressed(button_token);
        })?;
        Ok(Self {
            system,
            button_token,
            seek_token,
            controls,
        })
    }

    pub(super) async fn run(self, app: TapeApp) {
        let mut views = Views::new(app);
        while let Some(next) = views.next().await {
            let state = next.state();
            let can_play = next.can_play();
            let can_pause = next.can_seek();
            let can_previous = next.can_previous();
            let can_next = next.can_next;
            let duration = next.track.as_ref().and_then(|track| track.duration_ms);
            let position = next.position_ms();
            let metadata = next.track.as_ref().map(|track| {
                (
                    HSTRING::from(&track.title),
                    HSTRING::from(&track.artist),
                    HSTRING::from(track.album.as_deref().unwrap_or_default()),
                )
            });
            *self.controls.lock().unwrap_or_else(PoisonError::into_inner) = next;
            let result = (|| {
                self.system.SetIsPlayEnabled(can_play)?;
                self.system.SetIsPauseEnabled(can_pause)?;
                self.system.SetIsStopEnabled(can_pause)?;
                self.system.SetIsPreviousEnabled(can_previous)?;
                self.system.SetIsNextEnabled(can_next)?;
                self.system.SetPlaybackStatus(match state {
                    PlaybackState::Playing => MediaPlaybackStatus::Playing,
                    PlaybackState::Paused => MediaPlaybackStatus::Paused,
                    PlaybackState::Stopped => MediaPlaybackStatus::Stopped,
                })?;
                let display = self.system.DisplayUpdater()?;
                if let Some((title, artist, album)) = metadata {
                    display.SetType(MediaPlaybackType::Music)?;
                    let music = display.MusicProperties()?;
                    music.SetTitle(&title)?;
                    music.SetArtist(&artist)?;
                    music.SetAlbumTitle(&album)?;
                } else {
                    display.ClearAll()?;
                }
                display.Update()?;
                let timeline = SystemMediaTransportControlsTimelineProperties::new()?;
                let end = time_span(duration.unwrap_or_default());
                timeline.SetEndTime(end)?;
                timeline.SetMaxSeekTime(end)?;
                timeline.SetPosition(time_span(position.min(duration.unwrap_or_default())))?;
                self.system.UpdateTimelineProperties(&timeline)?;
                self.system.SetIsEnabled(can_play)
            })();
            if let Err(error) = result {
                log::warn!("updating Windows media controls: {error}");
            }
        }
    }
}

impl Drop for MediaControls {
    fn drop(&mut self) {
        let _ = self.system.RemoveButtonPressed(self.button_token);
        let _ = self
            .system
            .RemovePlaybackPositionChangeRequested(self.seek_token);
        let _ = self.system.SetIsEnabled(false);
    }
}

fn time_span(milliseconds: u64) -> TimeSpan {
    TimeSpan {
        Duration: milliseconds.saturating_mul(10_000).min(i64::MAX as u64) as i64,
    }
}
