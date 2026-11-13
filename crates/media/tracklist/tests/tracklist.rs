//! Each behaviour of the tracklist, as ADR 0007 describes it.

use std::collections::BTreeSet;

use tape_tracklist::{Repeat, Tracklist};

fn list(len: u32) -> Vec<u32> {
    (1..=len).collect()
}

fn nexts(tracklist: &mut Tracklist<u32>, n: usize) -> Vec<Option<u32>> {
    (0..n).map(|_| tracklist.next()).collect()
}

#[test]
fn a_list_plays_from_the_track_clicked_with_the_earlier_ones_behind() {
    let mut tracklist = Tracklist::new();
    assert_eq!(tracklist.play_list(list(5), 2, None), Some(3));
    assert_eq!(tracklist.head(), Some(2));
    assert_eq!(tracklist.recent(5), vec![2, 1]);
    assert_eq!(nexts(&mut tracklist, 3), vec![Some(4), Some(5), None]);
    // At the end the head stays.
    assert_eq!(tracklist.current(), Some(5));
    assert_eq!(tracklist.previous(), Some(4));
}

#[test]
fn an_empty_list_or_a_start_outside_changes_nothing() {
    let mut tracklist: Tracklist<u32> = Tracklist::new();
    assert_eq!(tracklist.play_list(Vec::new(), 0, None), None);
    assert_eq!(tracklist.play_list(list(3), 3, Some(7)), None);
    assert!(tracklist.is_empty());
    assert_eq!(tracklist.version(), 0);
}

#[test]
fn tracks_added_play_before_the_rest_and_then_stay_on_the_tape() {
    let mut tracklist = Tracklist::new();
    tracklist.play_list(list(4), 0, None);
    tracklist.add_to_queue(&[10, 11]);
    tracklist.play_next(&[20]);
    assert_eq!(
        tracklist.added_entries(0..tracklist.added_len()),
        &[20, 10, 11]
    );
    assert_eq!(tracklist.upcoming(10), vec![20, 10, 11, 2, 3, 4]);

    assert_eq!(nexts(&mut tracklist, 2), vec![Some(20), Some(10)]);
    assert_eq!(tracklist.added_entries(0..tracklist.added_len()), &[11]);
    // Played, they are history like any other track.
    assert_eq!(
        tracklist.entries(0..tracklist.len()),
        vec![1, 20, 10, 2, 3, 4]
    );
    assert_eq!(tracklist.previous(), Some(20));
    // Going back does not put them back in the added tracks.
    assert_eq!(tracklist.added_entries(0..tracklist.added_len()), &[11]);
}

#[test]
fn a_new_list_replaces_history_upcoming_and_added_tracks() {
    let mut tracklist = Tracklist::new();
    tracklist.play_list(list(3), 0, None);
    tracklist.add_to_queue(&[50]);
    tracklist.play_list(vec![7, 8, 9], 1, None);
    assert_eq!(tracklist.entries(0..tracklist.len()), vec![7, 8, 9]);
    assert_eq!(tracklist.current(), Some(8));
    assert_eq!(tracklist.upcoming(5), vec![9]);
}

#[test]
fn jumping_ahead_leaves_the_tracks_passed_in_the_history() {
    let mut tracklist = Tracklist::new();
    tracklist.play_list(list(6), 0, None);
    assert_eq!(tracklist.jump(4), Some(5));
    assert_eq!(tracklist.recent(10), vec![4, 3, 2, 1]);
    assert_eq!(tracklist.jump(1), Some(2));
    assert_eq!(tracklist.upcoming(10), vec![3, 4, 5, 6]);
    assert_eq!(tracklist.jump(6), None);
}

#[test]
fn jumping_to_an_added_track_writes_those_before_it_as_played() {
    let mut tracklist = Tracklist::new();
    tracklist.play_list(list(3), 0, None);
    tracklist.add_to_queue(&[10, 11, 12]);
    assert_eq!(tracklist.jump_added(1), Some(11));
    assert_eq!(tracklist.added_entries(0..tracklist.added_len()), &[12]);
    assert_eq!(tracklist.recent(3), vec![10, 1]);
    assert_eq!(tracklist.upcoming(5), vec![12, 2, 3]);
}

#[test]
fn playing_one_track_inserts_it_and_keeps_the_rest() {
    let mut tracklist = Tracklist::new();
    tracklist.play_track(42);
    assert_eq!(tracklist.current(), Some(42));
    tracklist.play_list(list(3), 0, None);
    tracklist.play_track(99);
    assert_eq!(tracklist.entries(0..tracklist.len()), vec![1, 99, 2, 3]);
    assert_eq!(tracklist.upcoming(5), vec![2, 3]);
}

#[test]
fn a_random_list_plays_each_track_once() {
    let mut tracklist = Tracklist::new();
    let first = tracklist.play_list(list(50), 0, Some(1234)).unwrap();
    let mut played = vec![first];
    while let Some(track) = tracklist.next() {
        played.push(track);
    }
    assert_eq!(played.len(), 50);
    assert_eq!(
        played.iter().copied().collect::<BTreeSet<_>>(),
        (1..=50).collect()
    );
    assert_ne!(played, (1..=50).collect::<Vec<_>>(), "not shuffled");
}

#[test]
fn the_same_seed_gives_the_same_order_and_another_one_another() {
    let order = |seed| {
        let mut tracklist = Tracklist::new();
        tracklist.play_list(list(30), 0, Some(seed));
        tracklist.upcoming(29)
    };
    assert_eq!(order(5), order(5));
    assert_ne!(order(5), order(6));
}

#[test]
fn shuffling_and_unshuffling_move_only_what_is_ahead() {
    let mut tracklist = Tracklist::new();
    tracklist.play_list(list(10), 0, None);
    tracklist.next();
    tracklist.next();
    tracklist.add_to_queue(&[99]);
    tracklist.set_shuffle(Some(3));
    assert!(tracklist.shuffled());
    assert_eq!(tracklist.current(), Some(3));
    assert_eq!(tracklist.recent(5), vec![2, 1]);
    let upcoming = tracklist.upcoming(20);
    assert_eq!(upcoming[0], 99);
    assert_eq!(
        upcoming[1..].iter().copied().collect::<BTreeSet<_>>(),
        (4..=10).collect()
    );

    tracklist.set_shuffle(None);
    assert!(!tracklist.shuffled());
    assert_eq!(tracklist.upcoming(20), vec![99, 4, 5, 6, 7, 8, 9, 10]);
}

#[test]
fn unshuffling_a_shuffled_list_gives_back_the_order_of_what_remains() {
    let mut tracklist = Tracklist::new();
    tracklist.play_list(list(20), 4, Some(77));
    let mut played = BTreeSet::from([tracklist.current().unwrap()]);
    for _ in 0..6 {
        played.insert(tracklist.next().unwrap());
    }
    tracklist.set_shuffle(None);
    let remaining: Vec<u32> = (1..=20).filter(|track| !played.contains(track)).collect();
    assert_eq!(tracklist.upcoming(20), remaining);
}

#[test]
fn repeat_all_goes_back_to_where_the_list_started() {
    let mut tracklist = Tracklist::new();
    tracklist.play_track(42);
    tracklist.play_list(vec![1, 2, 3], 1, None);
    tracklist.set_repeat(Repeat::All);
    assert_eq!(tracklist.upcoming(5), vec![3, 1, 2, 3, 1]);
    assert_eq!(nexts(&mut tracklist, 3), vec![Some(3), Some(1), Some(2)]);
    // The track played before the list is not repeated.
    assert_eq!(tracklist.recent(1), vec![1]);
}

#[test]
fn repeat_one_is_the_players_and_next_moves_on() {
    let mut tracklist = Tracklist::new();
    tracklist.play_list(list(3), 0, None);
    tracklist.set_repeat(Repeat::One);
    assert_eq!(tracklist.next(), Some(2));
    assert_eq!(tracklist.upcoming(3), vec![3]);
}

#[test]
fn history_can_be_swapped_but_only_upcoming_can_be_removed() {
    let mut tracklist = Tracklist::new();
    tracklist.play_list(list(5), 1, None);
    assert!(tracklist.swap(0, 3), "history can be swapped");
    assert!(tracklist.swap(0, 3));
    assert!(!tracklist.swap(1, 3), "the current track");
    assert!(!tracklist.swap(2, 5), "past the end");
    assert!(tracklist.swap(2, 4));
    assert_eq!(tracklist.upcoming(5), vec![5, 4, 3]);
    assert_eq!(tracklist.remove(3), Some(4));
    assert_eq!(tracklist.remove(1), None);
    assert_eq!(tracklist.upcoming(5), vec![5, 3]);
}

#[test]
fn the_added_tracks_can_be_swapped_removed_and_cleared() {
    let mut tracklist = Tracklist::new();
    tracklist.add_to_queue(&[1, 2, 3]);
    assert!(tracklist.swap_added(0, 2));
    assert!(!tracklist.swap_added(0, 3));
    assert_eq!(
        tracklist.added_entries(0..tracklist.added_len()),
        &[3, 2, 1]
    );
    assert_eq!(tracklist.remove_added(1), Some(2));
    assert_eq!(tracklist.remove_added(5), None);
    tracklist.clear_added();
    assert!(tracklist.added_entries(0..tracklist.added_len()).is_empty());
}

#[test]
fn added_tracks_play_on_an_empty_tape() {
    let mut tracklist = Tracklist::new();
    tracklist.add_to_queue(&[1, 2]);
    assert_eq!(tracklist.current(), None);
    assert_eq!(tracklist.upcoming(5), vec![1, 2]);
    assert_eq!(nexts(&mut tracklist, 3), vec![Some(1), Some(2), None]);
}

#[test]
fn a_forgotten_track_is_gone_from_everywhere() {
    let mut tracklist = Tracklist::new();
    tracklist.play_list(list(6), 0, Some(9));
    tracklist.next();
    tracklist.add_to_queue(&[3, 3]);
    for track in 1..=6 {
        tracklist.forget(track);
        let everywhere: Vec<u32> = tracklist
            .entries(0..tracklist.len())
            .into_iter()
            .chain(
                tracklist
                    .added_entries(0..tracklist.added_len())
                    .iter()
                    .copied(),
            )
            .collect();
        assert!(
            !everywhere.contains(&track),
            "{track} still in {everywhere:?}"
        );
    }
    assert!(tracklist.is_empty());
    assert_eq!(tracklist.current(), None);
}

#[test]
fn forgetting_the_current_track_moves_the_head_after_or_before_at_the_end() {
    let mut tracklist = Tracklist::new();
    tracklist.play_list(list(3), 1, None);
    tracklist.forget(2);
    assert_eq!(tracklist.current(), Some(3));
    tracklist.forget(3);
    assert_eq!(tracklist.current(), Some(1));
}

#[test]
fn the_version_changes_with_every_change() {
    let mut tracklist = Tracklist::new();
    let mut seen = tracklist.version();
    let mut changed = |tracklist: &Tracklist<u32>| {
        assert!(tracklist.version() > seen);
        seen = tracklist.version();
    };
    tracklist.play_list(list(3), 0, None);
    changed(&tracklist);
    tracklist.next();
    changed(&tracklist);
    tracklist.add_to_queue(&[9]);
    changed(&tracklist);
    tracklist.set_repeat(Repeat::All);
    changed(&tracklist);
    let before = tracklist.version();
    tracklist.set_repeat(Repeat::All);
    tracklist.clear_added();
    tracklist.clear_added();
    assert!(tracklist.version() > before);
}

#[test]
fn short_shuffled_lists_play_each_track_once_from_any_start() {
    for len in 1..=4u32 {
        for start in 0..len as usize {
            for seed in 0..20 {
                let mut tracklist = Tracklist::new();
                let first = tracklist.play_list(list(len), start, Some(seed));
                assert!(first.is_some());
                let mut played = vec![first.unwrap()];
                played.extend(tracklist.upcoming(10));
                played.sort_unstable();
                assert_eq!(played, list(len), "len {len}, start {start}, seed {seed}");
            }
        }
    }
}

#[test]
fn a_list_holding_a_track_twice_gets_its_order_back() {
    let mut tracklist = Tracklist::new();
    tracklist.play_list(vec![0, 1, 2, 1, 3], 0, Some(42));
    tracklist.set_shuffle(None);
    let first = tracklist.current().unwrap();
    let mut expected = vec![0, 1, 2, 1, 3];
    expected.remove(expected.iter().rposition(|t| *t == first).unwrap());
    assert_eq!(tracklist.upcoming(4), expected);
}

#[test]
fn the_list_order_comes_back_after_swaps_too() {
    let mut tracklist = Tracklist::new();
    tracklist.play_list(vec![0, 1, 2], 0, None);
    tracklist.swap(1, 2);
    assert_eq!(tracklist.upcoming(2), vec![2, 1]);
    tracklist.set_shuffle(None);
    assert_eq!(tracklist.upcoming(2), vec![1, 2]);
}

#[test]
fn asking_for_more_upcoming_tracks_than_there_are_is_fine() {
    let tracklist: Tracklist<u32> = Tracklist::new();
    assert!(tracklist.upcoming(usize::MAX).is_empty());
    let mut tracklist = Tracklist::new();
    tracklist.play_list(list(3), 0, None);
    assert_eq!(tracklist.upcoming(usize::MAX), vec![2, 3]);
}

#[test]
fn added_tracks_on_the_tape_are_repeated_with_the_list() {
    let mut tracklist = Tracklist::new();
    tracklist.play_list(vec![1, 2], 0, None);
    tracklist.add_to_queue(&[7]);
    tracklist.next();
    assert_eq!(tracklist.entries(0..4), [1, 7, 2]);
    tracklist.set_repeat(Repeat::All);
    assert_eq!(tracklist.upcoming(4), [2, 1, 7, 2]);
    assert_eq!(tracklist.remove(2), Some(2));
    assert_eq!(tracklist.upcoming(4), [1, 7, 1, 7]);
}

#[test]
fn a_long_source_and_its_history_stay_on_disk() {
    let mut tracklist = Tracklist::new();
    let mut source = tracklist.source();
    for i in 0..100_000u32 {
        source.push(i).unwrap();
    }
    tracklist.play_source(source.finish().unwrap(), 75_000, None);
    tracklist.next();
    assert!(tracklist.swap(10, 90_000));
    assert_eq!(tracklist.recent(1), [75_000]);
    assert_eq!(tracklist.written_out(), 0);
    assert_eq!(tracklist.take_error(), None);
}
