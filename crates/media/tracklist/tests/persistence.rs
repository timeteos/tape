use tape_tracklist::{Repeat, Tracklist};

#[test]
fn reopen_restores_sources_head_edits_and_queue_pointer() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("tracklist.db");
    let mut list = Tracklist::<u32>::open(&path).unwrap();
    list.create_list((0..100).collect(), 60, None);
    list.add_to_queue(&[200, 201]);
    // 200 is at pos 61, 201 is at pos 62 (both in Queue); history pos 4 goes
    // to the Queue's end, and the current track to 59.
    assert!(list.move_entry(4, 62, true));
    list.set_repeat(Repeat::All);
    let upcoming = list.upcoming(50);
    let recent = list.recent(50);
    assert_eq!(list.take_error(), None);
    drop(list);
    let list = Tracklist::<u32>::open(&path).unwrap();
    assert_eq!(list.head(), Some(59));
    assert_eq!(list.upcoming(50), upcoming);
    assert_eq!(list.recent(50), recent);
    assert_eq!(list.queue_len(), 3);
    assert_eq!(list.read_queue(0..50), [200, 201, 4]);
    assert_eq!(list.repeat(), Repeat::All);
}

#[test]
fn random_order_survives_restart_and_contains_every_track_once() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("tracklist.db");
    let mut list = Tracklist::open(&path).unwrap();
    list.create_list((0..127u32).collect(), 0, Some(42));
    let order = list.read(0..127);
    let mut sorted = order.clone();
    sorted.sort();
    assert_eq!(sorted, (0..127).collect::<Vec<_>>());
    drop(list);
    let list = Tracklist::<u32>::open(path).unwrap();
    assert_eq!(list.read(0..127), order);
}

#[test]
fn jumping_to_queued_entry_moves_only_head_and_clear_is_persisted() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("tracklist.db");
    let mut list = Tracklist::open(&path).unwrap();
    list.create_list(vec![1, 2, 3], 0, None);
    list.add_to_queue(&[4, 5, 6]);
    assert_eq!(list.read(0..10), [1, 4, 5, 6, 2, 3]);
    assert_eq!(list.jump(2), Some(5));
    assert_eq!(list.read(0..10), [1, 4, 5, 6, 2, 3]);
    assert_eq!(list.queue_len(), 1);
    assert_eq!(list.read_queue(0..10), [6]);
    assert!(!list.move_entry(2, 3, false));
    list.clear();
    assert_eq!(list.take_error(), None);
    drop(list);
    assert!(Tracklist::<u32>::open(path).unwrap().is_empty());
}

#[test]
fn replacement_erases_history_and_queued_entries() {
    let mut list = Tracklist::new();
    list.create_list(vec![1, 2, 3], 1, None);
    list.add_to_queue(&[4]);
    list.create_list(vec![5, 6], 0, None);
    assert_eq!(list.read(0..10), [5, 6]);
    assert_eq!(list.queue_len(), 0);
    list.next();
    assert!(!list.has_upcoming());
}

#[test]
fn large_sources_and_additions_are_read_by_range() {
    let mut list = Tracklist::new();
    let mut source = list.source();
    for i in 0..10_000u32 {
        source.push(i).unwrap();
    }
    list.create(source.finish().unwrap(), 9_000, None);
    assert_eq!(list.recent(2), [8999, 8998]);
    assert_eq!(list.read_history(8998..9000), [8998, 8999]);
    let mut source = list.source();
    for i in 10_000..20_000 {
        source.push(i).unwrap();
    }
    list.queue_source(source.finish().unwrap(), false);
    assert_eq!(list.queue_len(), 10_000);
    assert_eq!(list.read_queue(9997..10050), [19997, 19998, 19999]);
    assert_eq!(list.read_upcoming(0..3), [9001, 9002, 9003]);
    assert_eq!(list.take_error(), None);
}

#[test]
fn queueing_a_stale_source_fails_without_corrupting_the_tape() {
    let mut list = Tracklist::new();
    let mut stale = list.source();
    stale.push(10).unwrap();
    stale.push(11).unwrap();
    let stale = stale.finish().unwrap();

    // Creating a new list deletes records from earlier unused sources.
    list.create_list(vec![1, 2], 0, None);
    let version = list.version();
    list.queue_source(stale, false);
    assert!(list.take_error().unwrap().contains("no longer available"));
    assert_eq!(list.version(), version);
    assert_eq!(list.len(), 2);
    assert_eq!(list.queue_len(), 0);
    assert_eq!(list.read(0..10), [1, 2]);
}

#[test]
fn cancelling_source_activation_rolls_back_the_whole_replacement() {
    let mut list = Tracklist::new();
    list.create_list(vec![1, 2, 3], 1, None);
    list.add_to_queue(&[10]);
    let mut source = list.source();
    for value in 0..1000 {
        source.push(value).unwrap();
    }
    let checks = std::cell::Cell::new(0);
    assert_eq!(
        list.create_unless(source.finish().unwrap(), 0, Some(42), || {
            checks.set(checks.get() + 1);
            checks.get() > 2
        }),
        None
    );
    assert_eq!(list.head(), Some(1));
    assert_eq!(list.read(0..10), [1, 2, 10, 3]);
    assert_eq!(list.read_queue(0..10), [10]);
    assert!(list.take_error().unwrap().contains("cancelled"));
}

#[test]
fn clearing_pending_entries_preserves_history_and_current_after_reopening() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("tracklist.db");
    let mut list = Tracklist::open(&path).unwrap();
    list.create_list(vec![1, 2, 3, 4], 1, None);
    list.add_to_queue(&[5, 6]);
    list.clear_upcoming();
    assert_eq!(list.take_error(), None);
    drop(list);
    let list = Tracklist::<u32>::open(path).unwrap();
    assert_eq!(list.head(), Some(1));
    assert_eq!(list.current(), Some(2));
    assert_eq!(list.read(0..10), [1, 2]);
    assert_eq!(list.queue_len(), 0);
    assert!(!list.has_upcoming());
}

#[test]
fn the_position_is_saved_for_the_current_entry_only() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("tracklist.db");
    let mut list = Tracklist::<u32>::open(&path).unwrap();
    assert_eq!(list.saved_position(), None);
    list.create_list(vec![1, 2, 3], 1, None);
    let version = list.version();
    list.save_position(1234);
    // Not an edit.
    assert_eq!(list.version(), version);
    assert_eq!(list.take_error(), None);
    drop(list);

    let mut list = Tracklist::<u32>::open(&path).unwrap();
    assert_eq!(list.saved_position(), Some(1234));
    list.next();
    assert_eq!(list.saved_position(), None);
    list.previous();
    assert_eq!(list.saved_position(), Some(1234));
}
