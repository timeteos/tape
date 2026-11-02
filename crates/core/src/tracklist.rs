use std::collections::VecDeque;

use crate::feistel::FeistelPermutation;

pub trait TrackListGenerator<T: Copy> {
    fn len(&self) -> usize;
    fn track_at(&self, index: usize) -> Option<T>;
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SliceGenerator<T: Copy> {
    tracks: Box<[T]>,
}

impl<T: Copy> SliceGenerator<T> {
    pub fn new(tracks: Vec<T>) -> Self {
        Self {
            tracks: tracks.into_boxed_slice(),
        }
    }
}

impl<T: Copy> TrackListGenerator<T> for SliceGenerator<T> {
    fn len(&self) -> usize {
        self.tracks.len()
    }

    fn track_at(&self, index: usize) -> Option<T> {
        self.tracks.get(index).copied()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShuffledGenerator<T: Copy> {
    tracks: Box<[T]>,
    anchor_index: usize,
    permutation: FeistelPermutation,
}

impl<T: Copy> ShuffledGenerator<T> {
    pub fn new(tracks: Vec<T>, anchor_index: usize, seed: u64) -> Option<Self> {
        (anchor_index < tracks.len()).then(|| Self {
            permutation: FeistelPermutation::new(tracks.len().saturating_sub(1), seed),
            tracks: tracks.into_boxed_slice(),
            anchor_index,
        })
    }

    fn source_index_for_rest_index(&self, rest_index: usize) -> usize {
        if rest_index >= self.anchor_index {
            rest_index + 1
        } else {
            rest_index
        }
    }
}

impl<T: Copy> TrackListGenerator<T> for ShuffledGenerator<T> {
    fn len(&self) -> usize {
        self.tracks.len()
    }

    fn track_at(&self, index: usize) -> Option<T> {
        if index >= self.tracks.len() {
            return None;
        }

        if index == 0 {
            return self.tracks.get(self.anchor_index).copied();
        }

        let rest_index = self.permutation.permute(index - 1);
        self.tracks
            .get(self.source_index_for_rest_index(rest_index))
            .copied()
    }
}

#[derive(Debug, Copy, Clone, PartialEq, Eq)]
pub enum At {
    History,
    Added,
    Generated,
}

#[derive(Debug, Copy, Clone, PartialEq, Eq)]
pub struct TrackListPosition {
    pub at: At,
    pub index: usize,
}

#[derive(Debug, Copy, Clone, PartialEq, Eq)]
pub struct TrackListPreviewEntry<T: Copy> {
    pub track: T,
    pub flat_index: usize,
    pub is_current: bool,
    pub position: Option<TrackListPosition>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TrackList<T: Copy, G> {
    playing: Option<T>,
    history: Vec<T>,
    added: VecDeque<T>,
    generated: G,
    generated_start: usize,
}

impl<T: Copy, G: TrackListGenerator<T>> TrackList<T, G> {
    pub fn new(generated: G) -> Self {
        Self {
            playing: None,
            history: Vec::new(),
            added: VecDeque::new(),
            generated,
            generated_start: 0,
        }
    }

    pub fn move_track(&mut self, _from: TrackListPosition, _to: TrackListPosition) {}

    pub fn add_next(&mut self, track: T) {
        self.added.push_front(track);
    }

    pub fn add_later(&mut self, track: T) {
        self.added.push_back(track);
    }

    pub fn next(&mut self) -> Option<T> {
        let next = if let Some(track) = self.added.pop_front() {
            track
        } else {
            let track = self.generated.track_at(self.generated_start)?;
            self.generated_start += 1;
            track
        };

        if let Some(current) = self.playing.replace(next) {
            self.history.push(current);
        }

        Some(next)
    }

    pub fn previous(&mut self) -> Option<T> {
        let previous = self.history.pop()?;

        if let Some(current) = self.playing.replace(previous) {
            self.added.push_front(current);
        }

        Some(previous)
    }

    pub fn click(&mut self, index: usize, at: At) -> Option<T> {
        match at {
            At::History => self.click_history(index),
            At::Added => self.click_added(index),
            At::Generated => self.click_generated(index),
        }
    }

    pub fn play_now(&mut self, track: T) {
        if let Some(current) = self.playing.replace(track) {
            self.history.push(current);
        }
    }

    pub fn current(&self) -> Option<T> {
        self.playing
    }

    pub fn current_flat_index(&self) -> Option<usize> {
        self.playing.map(|_| self.history.len())
    }

    pub fn len(&self) -> usize {
        self.history.len()
            + usize::from(self.playing.is_some())
            + self.added.len()
            + self.generated_len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    pub fn generated_len(&self) -> usize {
        self.generated.len().saturating_sub(self.generated_start)
    }

    pub fn find_position(&self, track: T) -> Option<TrackListPosition>
    where
        T: PartialEq,
    {
        if let Some(index) = self
            .history
            .iter()
            .position(|candidate| *candidate == track)
        {
            return Some(TrackListPosition {
                at: At::History,
                index,
            });
        }

        if self.playing.is_some_and(|current| current == track) {
            return None;
        }

        if let Some(index) = self.added.iter().position(|candidate| *candidate == track) {
            return Some(TrackListPosition {
                at: At::Added,
                index,
            });
        }

        for index in 0..self.generated_len() {
            if self.generated.track_at(self.generated_start + index) == Some(track) {
                return Some(TrackListPosition {
                    at: At::Generated,
                    index,
                });
            }
        }

        None
    }

    pub fn preview(&self, start: usize, len: usize) -> Vec<TrackListPreviewEntry<T>> {
        let end = self.len().min(start.saturating_add(len));
        let mut entries = Vec::with_capacity(end.saturating_sub(start));

        for flat_index in start..end {
            if let Some(entry) = self.entry_at(flat_index) {
                entries.push(entry);
            }
        }

        entries
    }

    fn click_history(&mut self, index: usize) -> Option<T> {
        if self.playing.is_none() || index >= self.history.len() {
            return None;
        }

        let after_selected = self.history.split_off(index + 1);
        let selected = self.history.pop()?;
        let current = self.playing.take()?;

        let mut added = VecDeque::with_capacity(after_selected.len() + 1 + self.added.len());
        added.extend(after_selected);
        added.push_back(current);
        added.extend(self.added.drain(..));

        self.added = added;
        self.playing = Some(selected);
        Some(selected)
    }

    fn click_added(&mut self, index: usize) -> Option<T> {
        if index >= self.added.len() {
            return None;
        }

        if let Some(current) = self.playing.take() {
            self.history.push(current);
        }

        for _ in 0..index {
            self.history
                .push(self.added.pop_front().expect("validated added index"));
        }

        let selected = self.added.pop_front()?;
        self.playing = Some(selected);
        Some(selected)
    }

    fn click_generated(&mut self, index: usize) -> Option<T> {
        if index >= self.generated_len() {
            return None;
        }

        if let Some(current) = self.playing.take() {
            self.history.push(current);
        }

        self.history.extend(self.added.drain(..));

        for offset in 0..index {
            self.history.push(
                self.generated
                    .track_at(self.generated_start + offset)
                    .expect("validated generated index"),
            );
        }

        let selected = self.generated.track_at(self.generated_start + index)?;
        self.generated_start += index + 1;
        self.playing = Some(selected);
        Some(selected)
    }

    fn entry_at(&self, flat_index: usize) -> Option<TrackListPreviewEntry<T>> {
        let history_len = self.history.len();
        if flat_index < history_len {
            return Some(TrackListPreviewEntry {
                track: self.history[flat_index],
                flat_index,
                is_current: false,
                position: Some(TrackListPosition {
                    at: At::History,
                    index: flat_index,
                }),
            });
        }

        let mut offset = flat_index - history_len;
        if let Some(current) = self.playing {
            if offset == 0 {
                return Some(TrackListPreviewEntry {
                    track: current,
                    flat_index,
                    is_current: true,
                    position: None,
                });
            }
            offset -= 1;
        }

        if offset < self.added.len() {
            return Some(TrackListPreviewEntry {
                track: self.added[offset],
                flat_index,
                is_current: false,
                position: Some(TrackListPosition {
                    at: At::Added,
                    index: offset,
                }),
            });
        }

        offset -= self.added.len();
        if offset < self.generated_len() {
            return Some(TrackListPreviewEntry {
                track: self.generated.track_at(self.generated_start + offset)?,
                flat_index,
                is_current: false,
                position: Some(TrackListPosition {
                    at: At::Generated,
                    index: offset,
                }),
            });
        }

        None
    }
}

#[cfg(test)]
mod tests {
    use super::{
        At, ShuffledGenerator, SliceGenerator, TrackList, TrackListGenerator, TrackListPosition,
    };

    fn generator(ids: &[u64]) -> SliceGenerator<u64> {
        SliceGenerator::new(ids.to_vec())
    }

    fn assert_nexts<G>(tracklist: &mut TrackList<u64, G>, expected: &[u64])
    where
        G: TrackListGenerator<u64>,
    {
        for expected_track in expected {
            assert_eq!(tracklist.next(), Some(*expected_track));
        }
    }

    #[test]
    fn add_next_inserts_directly_after_current_track() {
        let mut tracklist = TrackList::new(generator(&[]));
        tracklist.play_now(1);
        tracklist.add_later(4);
        tracklist.add_later(5);
        tracklist.add_next(2);
        tracklist.add_next(3);

        assert_nexts(&mut tracklist, &[3, 2, 4, 5]);
    }

    #[test]
    fn add_later_preserves_append_order() {
        let mut tracklist = TrackList::new(generator(&[]));
        tracklist.play_now(1);
        tracklist.add_later(2);
        tracklist.add_later(3);
        tracklist.add_later(4);

        assert_nexts(&mut tracklist, &[2, 3, 4]);
    }

    #[test]
    fn previous_moves_back_without_losing_the_current_track() {
        let mut tracklist = TrackList::new(generator(&[]));
        tracklist.play_now(1);
        tracklist.add_later(2);
        tracklist.add_later(3);

        assert_eq!(tracklist.next(), Some(2));
        assert_eq!(tracklist.previous(), Some(1));
        assert_nexts(&mut tracklist, &[2, 3]);
    }

    #[test]
    fn clicking_history_rebuilds_future_as_one_contiguous_list() {
        let mut tracklist = TrackList::new(generator(&[]));
        tracklist.play_now(1);
        tracklist.add_later(2);
        tracklist.add_later(3);
        tracklist.add_later(4);

        assert_eq!(tracklist.next(), Some(2));
        assert_eq!(tracklist.next(), Some(3));
        assert_eq!(tracklist.click(0, At::History), Some(1));

        assert_nexts(&mut tracklist, &[2, 3, 4]);
    }

    #[test]
    fn clicking_added_skips_forward_and_keeps_the_rest_in_order() {
        let mut tracklist = TrackList::new(generator(&[]));
        tracklist.play_now(1);
        tracklist.add_later(2);
        tracklist.add_later(3);
        tracklist.add_later(4);
        assert_eq!(tracklist.click(1, At::Added), Some(3));

        assert_eq!(tracklist.previous(), Some(2));
        assert_eq!(tracklist.previous(), Some(1));
        assert_nexts(&mut tracklist, &[2, 3, 4]);
    }

    #[test]
    fn clicking_generated_puts_everything_before_it_into_history() {
        let mut tracklist = TrackList::new(generator(&[10_000, 10_001, 10_002]));
        tracklist.play_now(1);
        tracklist.add_later(2);
        tracklist.add_later(3);
        assert_eq!(tracklist.click(1, At::Generated), Some(10_001));

        assert_eq!(tracklist.previous(), Some(10_000));
        assert_eq!(tracklist.previous(), Some(3));
        assert_eq!(tracklist.previous(), Some(2));
        assert_eq!(tracklist.previous(), Some(1));
        assert_eq!(tracklist.next(), Some(2));
        assert_eq!(tracklist.next(), Some(3));
        assert_eq!(tracklist.next(), Some(10_000));
        assert_eq!(tracklist.next(), Some(10_001));
    }

    #[test]
    fn play_now_replaces_current_track_without_rewriting_future() {
        let mut tracklist = TrackList::new(generator(&[]));
        tracklist.play_now(1);
        tracklist.add_later(2);
        tracklist.add_later(3);
        tracklist.play_now(99);

        assert_eq!(tracklist.previous(), Some(1));
        assert_eq!(tracklist.next(), Some(99));
        assert_nexts(&mut tracklist, &[2, 3]);
    }

    #[test]
    fn preview_exposes_a_flat_list_with_click_targets() {
        let mut tracklist = TrackList::new(generator(&[10, 11, 12]));
        tracklist.play_now(1);
        tracklist.add_later(2);
        tracklist.add_later(3);

        let preview = tracklist.preview(0, 6);
        assert_eq!(preview.len(), 6);
        assert_eq!(preview[0].track, 1);
        assert!(preview[0].is_current);
        assert_eq!(preview[0].position, None);
        assert_eq!(
            preview[1].position,
            Some(TrackListPosition {
                at: At::Added,
                index: 0,
            })
        );
        assert_eq!(
            preview[3].position,
            Some(TrackListPosition {
                at: At::Generated,
                index: 0,
            })
        );
    }

    #[test]
    fn find_position_locates_tracks_in_each_clickable_section() {
        let mut tracklist = TrackList::new(generator(&[10, 11, 12]));
        tracklist.play_now(1);
        tracklist.add_later(2);
        tracklist.add_later(3);
        assert_eq!(tracklist.next(), Some(2));

        assert_eq!(
            tracklist.find_position(1),
            Some(TrackListPosition {
                at: At::History,
                index: 0,
            })
        );
        assert_eq!(
            tracklist.find_position(3),
            Some(TrackListPosition {
                at: At::Added,
                index: 0,
            })
        );
        assert_eq!(
            tracklist.find_position(10),
            Some(TrackListPosition {
                at: At::Generated,
                index: 0,
            })
        );
        assert_eq!(tracklist.find_position(2), None);
    }

    #[test]
    fn shuffled_generator_keeps_anchor_first_without_copying_rest() {
        let generator = ShuffledGenerator::new(vec![1, 2, 3, 4], 1, 42).unwrap();

        let ids = (0..generator.len())
            .filter_map(|index| generator.track_at(index))
            .collect::<Vec<_>>();

        assert_eq!(ids[0], 2);
        assert_eq!(ids.len(), 4);
        assert!(ids.contains(&1));
        assert!(ids.contains(&2));
        assert!(ids.contains(&3));
        assert!(ids.contains(&4));
    }
}
