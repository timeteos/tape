//! Where desktop players play, for the session: this computer or AirPlay speakers.
use std::{collections::HashMap, net::SocketAddr};
use tokio::sync::watch;

/// The volume of a speaker nobody has set yet.
pub const DEFAULT_VOLUME: f32 = 0.3;

/// The MAC part of the speaker's mDNS instance name (`<MAC>@<name>`).
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct SpeakerId(pub String);

/// An AirPlay speaker found on the network.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Speaker {
    pub id: SpeakerId,
    pub name: String,
    pub address: SocketAddr,
}

pub(super) type Volumes = HashMap<SpeakerId, f32>;
pub(super) fn volume_of(volumes: &Volumes, id: &SpeakerId) -> f32 {
    volumes.get(id).copied().unwrap_or(DEFAULT_VOLUME)
}

/// Where desktop players play, for the session (not saved): this computer when
/// no speaker is selected, else every selected AirPlay speaker together.
///
/// Membership and volumes are separate channels: a membership change moves the
/// stream, a volume change never does.
#[derive(Clone)]
pub struct OutputSelection {
    speakers: watch::Sender<Vec<Speaker>>,
    volumes: watch::Sender<Volumes>,
}
impl Default for OutputSelection {
    fn default() -> Self {
        Self {
            speakers: watch::channel(Vec::new()).0,
            volumes: watch::channel(Volumes::new()).0,
        }
    }
}
impl OutputSelection {
    /// Plays on this computer.
    pub fn use_computer(&self) {
        self.speakers.send_if_modified(|speakers| {
            let changed = !speakers.is_empty();
            speakers.clear();
            changed
        });
    }
    /// Adds the speaker to the selection, or removes it if it is there.
    pub fn toggle(&self, speaker: Speaker) {
        self.speakers.send_modify(|speakers| {
            match speakers.iter().position(|s| s.id == speaker.id) {
                Some(index) => {
                    speakers.remove(index);
                }
                None => speakers.push(speaker),
            }
        });
    }
    /// Updates the selected speakers that `found` lists differently (a new
    /// address); one not listed keeps its last known value.
    pub(super) fn refresh(&self, found: &[Speaker]) {
        self.speakers.send_if_modified(|selected| {
            let mut changed = false;
            for speaker in selected {
                let new = found.iter().find(|f| f.id == speaker.id);
                if let Some(new) = new.filter(|new| *new != speaker) {
                    *speaker = new.clone();
                    changed = true;
                }
            }
            changed
        });
    }
    /// The selected speakers; empty means this computer.
    pub fn speakers(&self) -> Vec<Speaker> {
        self.speakers.borrow().clone()
    }
    /// From 0 to 1; [`DEFAULT_VOLUME`] if never set.
    pub fn volume(&self, id: &SpeakerId) -> f32 {
        volume_of(&self.volumes.borrow(), id)
    }
    pub fn set_volume(&self, id: &SpeakerId, volume: f32) {
        self.volumes.send_modify(|volumes| {
            volumes.insert(id.clone(), volume.clamp(0.0, 1.0));
        });
    }
    pub(super) fn subscribe_speakers(&self) -> watch::Receiver<Vec<Speaker>> {
        self.speakers.subscribe()
    }
    pub(super) fn subscribe_volumes(&self) -> watch::Receiver<Volumes> {
        self.volumes.subscribe()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn speaker(mac: &str) -> Speaker {
        Speaker {
            id: SpeakerId(mac.into()),
            name: mac.into(),
            address: "192.168.1.2:7000".parse().unwrap(),
        }
    }

    #[test]
    fn toggling_adds_and_removes_and_use_computer_clears() {
        let selection = OutputSelection::default();
        let mut seen = selection.subscribe_speakers();
        selection.toggle(speaker("a"));
        selection.toggle(speaker("b"));
        selection.toggle(speaker("a"));
        assert_eq!(selection.speakers(), [speaker("b")]);
        assert!(seen.has_changed().unwrap());
        seen.borrow_and_update();
        selection.use_computer();
        assert!(selection.speakers().is_empty() && seen.has_changed().unwrap());
        seen.borrow_and_update();
        selection.use_computer();
        assert!(!seen.has_changed().unwrap(), "no change, no move");
    }

    #[test]
    fn discovery_updates_selected_speakers_only() {
        let selection = OutputSelection::default();
        selection.toggle(speaker("a"));
        selection.toggle(speaker("c"));
        let mut seen = selection.subscribe_speakers();
        let mut moved = speaker("a");
        moved.address = "192.168.1.9:7000".parse().unwrap();
        selection.refresh(&[speaker("a"), speaker("b")]);
        assert!(!seen.has_changed().unwrap(), "same values, no move");
        selection.refresh(&[moved.clone(), speaker("b")]);
        assert!(seen.has_changed().unwrap());
        // "b" is not selected, "c" is missing and stays.
        assert_eq!(selection.speakers(), [moved, speaker("c")]);
        seen.borrow_and_update();
    }

    #[test]
    fn volumes_default_clamp_and_never_move_the_stream() {
        let selection = OutputSelection::default();
        let id = SpeakerId("a".into());
        let speakers = selection.subscribe_speakers();
        assert_eq!(selection.volume(&id), DEFAULT_VOLUME);
        selection.set_volume(&id, 1.5);
        assert_eq!(selection.volume(&id), 1.0);
        assert!(!speakers.has_changed().unwrap());
    }
}
