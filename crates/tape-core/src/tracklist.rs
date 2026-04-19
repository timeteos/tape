#[derive(Debug, Copy, Clone, PartialEq, Eq, Hash)]
pub struct Track(pub u64);

struct FeistelTrackGenerator {
    next_id: u64,
}

impl FeistelTrackGenerator {
    fn new() -> Self {
        Self { next_id: 10_000 }
    }

    pub fn take(&mut self, n: usize) -> Vec<Track> {
        (0..n).filter_map(|_| self.next()).collect()
    }

    pub fn next(&mut self) -> Option<Track> {
        let track = Track(self.next_id);
        self.next_id = self.next_id.saturating_add(1);
        Some(track)
    }
}

pub struct TrackList {
    playing: Option<Track>,
    history: Vec<Track>,
    added: Vec<Track>,
    generated: Vec<Track>,
    generator: FeistelTrackGenerator,
}

#[derive(Debug, Copy, Clone, PartialEq, Eq)]
pub enum At {
    History,
    Added,
    Generated,
}

// generate a permutation of the tracks
// swap elements inside it
// add new tracks for ""

impl TrackList {
    pub fn new() -> Self {
        let mut generator = FeistelTrackGenerator::new();
        let generated = generator.take(100);
        Self {
            playing: None,
            history: vec![],
            added: vec![],
            generated,
            generator,
        }
    }

    pub fn move_track(&mut self, _i: (usize, At), _j: (usize, At)) {}

    pub fn add_next(&mut self, added: Track) {
        self.added.insert(0, added);
    }

    pub fn add_later(&mut self, added: Track) {
        self.added.push(added);
    }

    pub fn next(&mut self) -> Option<Track> {
        let next_track = if !self.added.is_empty() {
            Some(self.added.remove(0))
        } else if !self.generated.is_empty() {
            Some(self.generated.remove(0))
        } else {
            self.generator.next()
        }?;

        if let Some(playing) = self.playing.replace(next_track) {
            self.history.push(playing);
        }

        Some(next_track)
    }

    pub fn previous(&mut self) -> Option<Track> {
        let previous = self.history.pop()?;

        if let Some(current) = self.playing.replace(previous) {
            self.added.insert(0, current);
        }

        Some(previous)
    }

    // when the user clicks on a track *inside the tracklist*
    pub fn click(&mut self, index: usize, at: At) {
        match at {
            At::History => {
                assert!(
                    self.playing.is_some(),
                    "you can't click the history if nothing's playing"
                );
                assert!(index < self.history.len(), "history index out of bounds");

                let mut after_selected = self.history.split_off(index + 1);
                let selected = self.history.pop().expect("history index must exist");
                let current = self.playing.take().expect("playing checked above");

                after_selected.push(current);
                after_selected.extend(self.added.drain(..));
                self.added = after_selected;
                self.playing = Some(selected);
            }
            At::Added => {
                assert!(index < self.added.len(), "added index out of bounds");

                if let Some(current) = self.playing.take() {
                    self.history.push(current);
                }

                self.history.extend(self.added.drain(..index));
                let selected = self.added.remove(0);
                self.playing = Some(selected);
            }
            At::Generated => {
                assert!(index < self.generated.len(), "generated index out of bounds");

                if let Some(current) = self.playing.take() {
                    self.history.push(current);
                }

                self.history.append(&mut self.added);
                self.history.extend(self.generated.drain(..index));
                let selected = self.generated.remove(0);
                self.playing = Some(selected);
            }
        }
    }

    // this does not affect the tracklist
    pub fn play_now(&mut self, track: Track) {
        match self.playing.replace(track) {
            None => {}
            Some(current) => self.history.push(current),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{At, Track, TrackList};

    fn track(id: u64) -> Track {
        Track(id)
    }

    fn assert_nexts(tracklist: &mut TrackList, expected: &[Track]) {
        for expected_track in expected {
            assert_eq!(tracklist.next(), Some(*expected_track));
        }
    }

    #[test]
    fn add_next_inserts_directly_after_current_track() {
        let mut tracklist = TrackList::new();
        tracklist.play_now(track(1));
        tracklist.add_later(track(4));
        tracklist.add_later(track(5));
        tracklist.add_next(track(2));
        tracklist.add_next(track(3));

        assert_nexts(&mut tracklist, &[track(3), track(2), track(4), track(5)]);
    }

    #[test]
    fn add_later_preserves_append_order() {
        let mut tracklist = TrackList::new();
        tracklist.play_now(track(1));
        tracklist.add_later(track(2));
        tracklist.add_later(track(3));
        tracklist.add_later(track(4));

        assert_nexts(&mut tracklist, &[track(2), track(3), track(4)]);
    }

    #[test]
    fn previous_moves_back_without_losing_the_current_track() {
        let mut tracklist = TrackList::new();
        tracklist.play_now(track(1));
        tracklist.add_later(track(2));
        tracklist.add_later(track(3));

        assert_eq!(tracklist.next(), Some(track(2)));
        assert_eq!(tracklist.previous(), Some(track(1)));
        assert_nexts(&mut tracklist, &[track(2), track(3)]);
    }

    #[test]
    fn clicking_history_rebuilds_future_as_one_contiguous_list() {
        let mut tracklist = TrackList::new();
        tracklist.play_now(track(1));
        tracklist.add_later(track(2));
        tracklist.add_later(track(3));
        tracklist.add_later(track(4));

        assert_eq!(tracklist.next(), Some(track(2)));
        assert_eq!(tracklist.next(), Some(track(3)));
        tracklist.click(0, At::History);

        assert_nexts(&mut tracklist, &[track(2), track(3), track(4)]);
    }

    #[test]
    fn clicking_added_skips_forward_and_keeps_the_rest_in_order() {
        let mut tracklist = TrackList::new();
        tracklist.play_now(track(1));
        tracklist.add_later(track(2));
        tracklist.add_later(track(3));
        tracklist.add_later(track(4));
        tracklist.click(1, At::Added);

        assert_eq!(tracklist.previous(), Some(track(2)));
        assert_eq!(tracklist.previous(), Some(track(1)));
        assert_nexts(&mut tracklist, &[track(2), track(3), track(4)]);
    }

    #[test]
    fn clicking_generated_puts_everything_before_it_into_history() {
        let mut tracklist = TrackList::new();
        tracklist.play_now(track(1));
        tracklist.add_later(track(2));
        tracklist.add_later(track(3));
        tracklist.click(1, At::Generated);

        assert_eq!(tracklist.previous(), Some(track(10_000)));
        assert_eq!(tracklist.previous(), Some(track(3)));
        assert_eq!(tracklist.previous(), Some(track(2)));
        assert_eq!(tracklist.previous(), Some(track(1)));
        assert_eq!(tracklist.next(), Some(track(2)));
        assert_eq!(tracklist.next(), Some(track(3)));
        assert_eq!(tracklist.next(), Some(track(10_000)));
        assert_eq!(tracklist.next(), Some(track(10_001)));
    }

    #[test]
    fn play_now_replaces_current_track_without_rewriting_future() {
        let mut tracklist = TrackList::new();
        tracklist.play_now(track(1));
        tracklist.add_later(track(2));
        tracklist.add_later(track(3));
        tracklist.play_now(track(99));

        assert_eq!(tracklist.previous(), Some(track(1)));
        assert_eq!(tracklist.next(), Some(track(99)));
        assert_nexts(&mut tracklist, &[track(2), track(3)]);
    }
}
