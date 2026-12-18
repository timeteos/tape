//! The picker controls the current output, never the player's sample gain.
use tape_app::{OutputVolume, VolumeControl};
use tape_player::desktop::OutputSelection;

#[cfg(target_os = "linux")]
#[path = "linux.rs"]
mod system;
#[cfg(target_os = "macos")]
#[path = "macos.rs"]
mod system;
#[cfg(target_os = "windows")]
#[path = "windows.rs"]
mod system;

pub(super) struct DesktopVolume(pub OutputSelection);

fn percent(level: f32) -> u8 {
    (level.clamp(0., 1.) * 100.).round() as u8
}

impl VolumeControl for DesktopVolume {
    fn outputs(&self) -> Vec<OutputVolume> {
        let speakers = self.0.speakers();
        if speakers.is_empty() {
            return system::read().into_iter().collect();
        }
        speakers
            .into_iter()
            .map(|speaker| OutputVolume {
                id: format!("airplay:{}", speaker.id.0),
                name: speaker.name,
                percent: percent(self.0.volume(&speaker.id)),
                muted: false,
            })
            .collect()
    }

    fn set(&self, id: &str, percent: u8) -> Result<(), String> {
        if percent > 100 {
            return Err("Invalid volume".into());
        }
        let speakers = self.0.speakers();
        if let Some(mac) = id.strip_prefix("airplay:") {
            let speaker = speakers
                .iter()
                .find(|s| s.id.0 == mac)
                .ok_or("AirPlay speaker changed")?;
            self.0.set_volume(&speaker.id, f32::from(percent) / 100.);
            return Ok(());
        }
        if speakers.is_empty() && system::set(id, percent) {
            Ok(())
        } else {
            Err("Audio output changed or volume unavailable".into())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tape_player::desktop::{Speaker, SpeakerId};

    #[test]
    fn only_active_airplay_speakers_are_adjustable() {
        let volume = DesktopVolume(OutputSelection::default());
        let speaker = |name: &str| Speaker {
            id: SpeakerId(name.into()),
            name: name.into(),
            address: "127.0.0.1:7000".parse().unwrap(),
        };
        let kitchen = speaker("Kitchen");
        volume.0.toggle(kitchen.clone());
        volume.0.toggle(speaker("Living room"));
        let outputs = volume.outputs();
        assert_eq!(outputs.len(), 2);
        let id = &outputs[0].id;
        assert!(volume.set(id, 101).is_err());
        assert!(volume.set("pipewire:1:1", 50).is_err());
        volume.set(id, 42).unwrap();
        assert_eq!(volume.outputs()[0].percent, 42);
        assert_eq!(volume.outputs()[1], outputs[1]);
        volume.0.toggle(kitchen);
        assert!(volume.set(id, 90).is_err());
        assert_eq!(volume.outputs(), vec![outputs[1].clone()]);
    }
}
