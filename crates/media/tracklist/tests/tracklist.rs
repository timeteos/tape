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
    assert_eq!(tracklist.create_list(list(5), 2, None), Some(3));
    assert_eq!(tracklist.head(), Some(2));
    assert_eq!(tracklist.read_history(0..10), vec![1, 2]);
    assert_eq!(tracklist.recent(5), vec![2, 1]);
    assert_eq!(nexts(&mut tracklist, 3), vec![Some(4), Some(5), None]);
    assert_eq!(tracklist.current(), Some(5));
    assert_eq!(tracklist.previous(), Some(4));
}

#[test]
fn an_empty_list_or_a_start_outside_changes_nothing() {
    let mut tracklist: Tracklist<u32> = Tracklist::new();
    assert_eq!(tracklist.create_list(Vec::new(), 0, None), None);
    assert_eq!(tracklist.create_list(list(3), 3, Some(7)), None);
    assert!(tracklist.is_empty());
    assert_eq!(tracklist.version(), 0);
}

#[test]
fn previous_then_next_returns_to_queued_track_without_skipping() {
    // Listening to X (1), queue A (10) and B (11), later C (2).
    let mut tracklist = Tracklist::new();
    tracklist.create_list(vec![1, 2], 0, None);
    tracklist.add_to_queue(&[10, 11]);
    assert_eq!(tracklist.read(0..10), vec![1, 10, 11, 2]);
    assert_eq!(tracklist.read_queue(0..10), vec![10, 11]);
    assert_eq!(tracklist.read_upcoming(0..10), vec![2]);

    // Switch to A, then Previous -> X, then Next -> A (not B), then B, then C.
    assert_eq!(tracklist.next(), Some(10));
    assert_eq!(tracklist.read_queue(0..10), vec![11]);
    assert_eq!(tracklist.previous(), Some(1));
    assert_eq!(tracklist.read_queue(0..10), vec![10, 11]);
    assert_eq!(tracklist.upcoming(10), vec![10, 11, 2]);
    assert_eq!(
        nexts(&mut tracklist, 4),
        vec![Some(10), Some(11), Some(2), None]
    );
    assert_eq!(tracklist.read(0..10), vec![1, 10, 11, 2]);
}

#[test]
fn previous_across_normal_tracks_keeps_playback_order_intact() {
    // History W (1), current X (2), queued A (10) & B (11), later C (3).
    let mut tracklist = Tracklist::new();
    tracklist.create_list(vec![1, 2, 3], 1, None);
    tracklist.add_to_queue(&[10, 11]);
    assert_eq!(tracklist.read(0..10), vec![1, 2, 10, 11, 3]);

    assert_eq!(tracklist.previous(), Some(1));
    assert_eq!(tracklist.read_queue(0..10), vec![2, 10, 11]);
    assert_eq!(tracklist.read_upcoming(0..10), vec![3]);
    assert_eq!(tracklist.upcoming(10), vec![2, 10, 11, 3]);
    assert_eq!(
        nexts(&mut tracklist, 5),
        vec![Some(2), Some(10), Some(11), Some(3), None]
    );
}

#[test]
fn tracks_added_play_before_the_rest_and_stay_in_place() {
    let mut tracklist = Tracklist::new();
    tracklist.create_list(list(4), 0, None);
    tracklist.add_to_queue(&[10, 11]);
    tracklist.play_next(&[20]);
    assert_eq!(tracklist.read_queue(0..10), vec![20, 10, 11]);
    assert_eq!(tracklist.upcoming(10), vec![20, 10, 11, 2, 3, 4]);

    assert_eq!(nexts(&mut tracklist, 2), vec![Some(20), Some(10)]);
    assert_eq!(tracklist.read_queue(0..10), vec![11]);
    assert_eq!(
        tracklist.read(0..tracklist.len()),
        vec![1, 20, 10, 11, 2, 3, 4]
    );
    assert_eq!(tracklist.previous(), Some(20));
    assert_eq!(tracklist.read_queue(0..10), vec![10, 11]);
    assert_eq!(tracklist.next(), Some(10));
    assert_eq!(tracklist.next(), Some(11));
}

#[test]
fn a_new_list_replaces_history_upcoming_and_queued_tracks() {
    let mut tracklist = Tracklist::new();
    tracklist.create_list(list(3), 0, None);
    tracklist.add_to_queue(&[50]);
    tracklist.create_list(vec![7, 8, 9], 1, None);
    assert_eq!(tracklist.read(0..tracklist.len()), vec![7, 8, 9]);
    assert_eq!(tracklist.current(), Some(8));
    assert_eq!(tracklist.upcoming(5), vec![9]);
    assert_eq!(tracklist.queue_len(), 0);
}

#[test]
fn jumping_never_changes_the_order_of_the_tracklist() {
    let mut tracklist = Tracklist::new();
    tracklist.create_list(vec![1, 2, 3], 0, None);
    tracklist.add_to_queue(&[10, 11]);
    let order = tracklist.read(0..tracklist.len());
    assert_eq!(order, vec![1, 10, 11, 2, 3]);

    // Jump forward past A & B directly to C (position 3).
    assert_eq!(tracklist.jump(3), Some(2));
    assert_eq!(tracklist.read(0..tracklist.len()), order);
    assert_eq!(tracklist.recent(5), vec![11, 10, 1]);
    assert_eq!(tracklist.queue_len(), 0);
    assert_eq!(tracklist.upcoming(5), vec![3]);

    // Jump to a queued entry (position 2 = 11).
    assert_eq!(tracklist.jump(2), Some(11));
    assert_eq!(tracklist.read(0..tracklist.len()), order);
    assert_eq!(tracklist.recent(5), vec![10, 1]);
    assert_eq!(tracklist.upcoming(5), vec![2, 3]);

    assert_eq!(tracklist.jump(5), None);
}

#[test]
fn playing_one_track_inserts_it_and_keeps_the_rest() {
    let mut tracklist = Tracklist::new();
    tracklist.play_track(42);
    assert_eq!(tracklist.current(), Some(42));
    tracklist.create_list(list(3), 0, None);
    tracklist.add_to_queue(&[10, 11]);
    tracklist.play_track(99);
    assert_eq!(
        tracklist.read(0..tracklist.len()),
        vec![1, 99, 10, 11, 2, 3]
    );
    assert_eq!(tracklist.read_queue(0..10), vec![10, 11]);
    assert_eq!(tracklist.upcoming(5), vec![10, 11, 2, 3]);
}

#[test]
fn a_record_is_found_by_id_ahead_of_the_head_first() {
    // Values made with their record's id, as the player's occurrences.
    let mut tracklist = Tracklist::<(u32, u64)>::new();
    let mut source = tracklist.source();
    for track in 1..=4 {
        source.push_with(|id| (track, id)).unwrap();
    }
    let source = source.finish().unwrap();
    tracklist.create(source.clone(), 2, None);
    tracklist.queue_source(source, false);
    let tape = tracklist.read(0..tracklist.len());
    let id = |track: u32| tape.iter().find(|(t, _)| *t == track).unwrap().1;
    // [1 2 (3) | 1 2 3 4 | 4]: the same records, twice.
    assert_eq!(tracklist.find_record(id(1)), Some(3));
    assert_eq!(tracklist.find_record(id(4)), Some(6));
    tracklist.jump(5);
    assert_eq!(tracklist.find_record(id(4)), Some(6));
    assert_eq!(tracklist.find_record(id(1)), Some(0), "wraps to the start");
    assert_eq!(tracklist.find_record(id(3)), Some(2));
    assert_eq!(tracklist.find_record(u64::MAX), None);

    // Played again after it was removed: the same record, back on the tape.
    let removed = id(2);
    tracklist.remove(4);
    tracklist.remove(1);
    assert_eq!(tracklist.find_record(removed), None);
    tracklist.play_record(removed, (2, removed));
    assert_eq!(tracklist.find_record(removed), tracklist.head());
    assert_eq!(tracklist.current(), Some((2, removed)));
    assert_eq!(tracklist.take_error(), None);
}

#[test]
fn a_random_list_plays_each_track_once() {
    let mut tracklist = Tracklist::new();
    let first = tracklist.create_list(list(50), 0, Some(1234)).unwrap();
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
        tracklist.create_list(list(30), 0, Some(seed));
        tracklist.upcoming(29)
    };
    assert_eq!(order(5), order(5));
    assert_ne!(order(5), order(6));
}

#[test]
fn repeat_all_goes_back_to_where_the_list_started() {
    let mut tracklist = Tracklist::new();
    tracklist.play_track(42);
    tracklist.create_list(vec![1, 2, 3], 1, None);
    tracklist.set_repeat(Repeat::All);
    assert_eq!(tracklist.upcoming(5), vec![3, 1, 2, 3, 1]);
    assert_eq!(nexts(&mut tracklist, 3), vec![Some(3), Some(1), Some(2)]);
    assert_eq!(tracklist.recent(1), vec![1]);
}

#[test]
fn repeat_one_is_the_players_and_next_moves_on() {
    let mut tracklist = Tracklist::new();
    tracklist.create_list(list(3), 0, None);
    tracklist.set_repeat(Repeat::One);
    assert_eq!(tracklist.next(), Some(2));
    assert_eq!(tracklist.upcoming(3), vec![3]);
}

#[test]
fn non_current_entries_can_be_moved_and_removed() {
    let mut tracklist = Tracklist::new();
    tracklist.create_list(list(5), 1, None);
    tracklist.play_next(&[99]);
    // Tape: [1 (history), 2 (current, head=1), 99 (queue), 3, 4, 5 (next up)]
    assert!(!tracklist.move_entry(1, 4, false), "the current track");
    assert!(!tracklist.move_entry(2, 6, false), "past the end");
    assert!(!tracklist.move_entry(0, 0, true), "History is not queued");
    assert!(
        !tracklist.move_entry(5, 2, false),
        "Next up starts after the Queue"
    );
    assert!(!tracklist.move_entry(5, 4, true), "the Queue ends before");
    // History into Next up: the current track and the Queue close up behind.
    assert!(tracklist.move_entry(0, 4, false));
    assert_eq!(tracklist.read(0..6), [2, 99, 3, 4, 1, 5]);
    assert_eq!(tracklist.head(), Some(0));
    assert_eq!(tracklist.read_queue(0..5), [99]);
    // Back into History, before the current track.
    assert!(tracklist.move_entry(4, 0, false));
    assert_eq!(tracklist.read(0..6), [1, 2, 99, 3, 4, 5]);
    assert_eq!(tracklist.head(), Some(1));
    // Next up into the Queue, at its end and at its start.
    assert!(tracklist.move_entry(5, 3, true));
    assert_eq!(tracklist.read_queue(0..5), [99, 5]);
    assert!(tracklist.move_entry(4, 2, true));
    assert_eq!(tracklist.read(0..6), [1, 2, 3, 99, 5, 4]);
    assert_eq!(tracklist.read_queue(0..5), [3, 99, 5]);
    // In place, out of the Queue and back in.
    assert!(tracklist.move_entry(4, 4, false));
    assert_eq!(tracklist.read_queue(0..5), [3, 99]);
    assert!(tracklist.move_entry(4, 4, true));
    assert_eq!(tracklist.read_queue(0..5), [3, 99, 5]);
    // A Queue moved out is none, then a move starts one again.
    for _ in 0..3 {
        assert!(tracklist.move_entry(2, 5, false));
    }
    assert_eq!(tracklist.read(0..6), [1, 2, 4, 3, 99, 5]);
    assert_eq!(tracklist.queue_len(), 0);
    assert!(tracklist.move_entry(5, 2, true));
    assert_eq!(tracklist.read_queue(0..5), [5]);
    assert_eq!(tracklist.upcoming(5), vec![5, 4, 3, 99]);
    // Back to the tape the rest of the test expects.
    assert!(tracklist.move_entry(5, 2, true));
    assert!(tracklist.move_entry(3, 3, false));
    assert_eq!(tracklist.read(0..6), [1, 2, 99, 5, 4, 3]);
    assert_eq!(tracklist.read_queue(0..5), [99]);

    // Remove from Next up, then from History (head and queue shift left together).
    assert_eq!(tracklist.remove(4), Some(4));
    assert_eq!(tracklist.remove(1), None, "the current track");
    assert_eq!(tracklist.remove(0), Some(1), "history can be removed");
    assert_eq!(tracklist.head(), Some(0));
    assert_eq!(tracklist.current(), Some(2));
    assert_eq!(tracklist.read_history(0..5), Vec::<u32>::new());
    assert_eq!(tracklist.read_queue(0..5), vec![99]);
    assert_eq!(tracklist.upcoming(5), vec![99, 5, 3]);

    // Remove from Queue.
    assert_eq!(tracklist.remove(1), Some(99));
    assert_eq!(tracklist.queue_len(), 0);
    assert_eq!(tracklist.upcoming(5), vec![5, 3]);
}

#[test]
fn queued_tracks_can_be_moved_removed_and_cleared() {
    let mut tracklist = Tracklist::new();
    tracklist.add_to_queue(&[1, 2, 3]);
    assert!(tracklist.move_entry(0, 2, true));
    assert!(!tracklist.move_entry(0, 3, true));
    assert_eq!(tracklist.read_queue(0..10), &[2, 3, 1]);
    assert!(tracklist.move_entry(1, 0, true));
    assert_eq!(tracklist.read_queue(0..10), &[3, 2, 1]);
    assert_eq!(tracklist.remove(1), Some(2));
    assert_eq!(tracklist.remove(5), None);
    tracklist.clear_queue();
    assert!(tracklist.is_empty());
    assert_eq!(tracklist.queue_len(), 0);
}

#[test]
fn queued_tracks_play_on_an_empty_tape() {
    let mut tracklist = Tracklist::new();
    tracklist.add_to_queue(&[1, 2]);
    assert_eq!(tracklist.current(), None);
    assert_eq!(tracklist.upcoming(5), vec![1, 2]);
    assert_eq!(nexts(&mut tracklist, 3), vec![Some(1), Some(2), None]);
}

#[test]
fn a_forgotten_track_is_gone_from_everywhere() {
    let mut tracklist = Tracklist::new();
    tracklist.create_list(list(6), 0, Some(9));
    tracklist.next();
    tracklist.add_to_queue(&[3, 3]);
    for track in 1..=6 {
        tracklist.forget(track);
        let everywhere = tracklist.read(0..tracklist.len());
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
    tracklist.create_list(list(3), 1, None);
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
    tracklist.create_list(list(3), 0, None);
    changed(&tracklist);
    tracklist.next();
    changed(&tracklist);
    tracklist.add_to_queue(&[9]);
    changed(&tracklist);
    tracklist.set_repeat(Repeat::All);
    changed(&tracklist);
    let before = tracklist.version();
    tracklist.set_repeat(Repeat::All);
    tracklist.clear_queue();
    tracklist.clear_queue();
    assert!(tracklist.version() > before);
}

#[test]
fn short_shuffled_lists_play_each_track_once_from_any_start() {
    for len in 1..=4u32 {
        for start in 0..len as usize {
            for seed in 0..20 {
                let mut tracklist = Tracklist::new();
                let first = tracklist.create_list(list(len), start, Some(seed));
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
fn asking_for_more_upcoming_tracks_than_there_are_is_fine() {
    let tracklist: Tracklist<u32> = Tracklist::new();
    assert!(tracklist.upcoming(usize::MAX).is_empty());
    let mut tracklist = Tracklist::new();
    tracklist.create_list(list(3), 0, None);
    assert_eq!(tracklist.upcoming(usize::MAX), vec![2, 3]);
}

#[test]
fn queued_tracks_on_the_tape_are_repeated_with_the_list() {
    let mut tracklist = Tracklist::new();
    tracklist.create_list(vec![1, 2], 0, None);
    tracklist.add_to_queue(&[7]);
    tracklist.next();
    assert_eq!(tracklist.read(0..4), [1, 7, 2]);
    tracklist.set_repeat(Repeat::All);
    assert_eq!(tracklist.upcoming(4), [2, 1, 7, 2]);
    assert_eq!(tracklist.remove(2), Some(2));
    assert_eq!(tracklist.upcoming(4), [1, 7, 1, 7]);
}

#[test]
fn draining_or_wrapping_past_queue_does_not_resurrect_history_into_queue() {
    let mut tracklist = Tracklist::new();
    tracklist.create_list(vec![1, 2, 3], 2, None);
    tracklist.add_to_queue(&[10]);
    tracklist.set_repeat(Repeat::All);
    // Advance onto the last queued track -> queue is now drained (queue_end normalized to 0).
    assert_eq!(tracklist.next(), Some(10));
    assert_eq!(tracklist.queue_len(), 0);
    // Wrapping to 0 under Repeat::All must not put [2, 3, 10] back in Queue.
    assert_eq!(tracklist.next(), Some(1));
    assert_eq!(tracklist.queue_len(), 0);
    assert_eq!(tracklist.read_upcoming(0..10), vec![2, 3, 10]);

    // Jumping past a pending queue also clears the queue boundary without reordering.
    tracklist.add_to_queue(&[20, 21]);
    assert_eq!(tracklist.jump(4), Some(3));
    assert_eq!(tracklist.queue_len(), 0);
    assert_eq!(tracklist.jump(0), Some(1));
    assert_eq!(tracklist.queue_len(), 0);
}

#[test]
fn forgetting_an_absent_track_does_not_bump_version() {
    let mut tracklist = Tracklist::new();
    tracklist.create_list(vec![1, 2, 3], 0, None);
    let version = tracklist.version();
    tracklist.forget(99);
    assert_eq!(tracklist.version(), version);
}

#[test]
fn a_long_source_and_its_history_stay_on_disk() {
    let mut tracklist = Tracklist::new();
    let mut source = tracklist.source();
    for i in 0..100_000u32 {
        source.push(i).unwrap();
    }
    tracklist.create(source.finish().unwrap(), 75_000, None);
    tracklist.next();
    assert!(tracklist.move_entry(10, 90_000, false));
    assert_eq!(tracklist.recent(1), [75_000]);
    assert_eq!(tracklist.take_error(), None);
}
