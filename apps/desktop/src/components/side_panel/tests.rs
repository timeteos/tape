use super::*;

#[test]
fn panel_width_uses_its_preferred_width_within_the_room() {
    assert_eq!(panel_width(1000., 200.), px(300.));
    assert_eq!(panel_width(1000., 420.), px(420.));
    assert_eq!(panel_width(1000., 900.), px(700.));
    assert_eq!(panel_width(350., 420.), px(350.));
    assert_eq!(panel_width(300., 420.), px(300.));
}

#[test]
fn full_view_starts_below_the_minimum_width_and_leaves_from_the_leave_width() {
    assert!(!is_full_view(false, 300.));
    assert!(is_full_view(false, 299.));
    assert!(is_full_view(true, 300.));
    assert!(is_full_view(true, 339.));
    assert!(!is_full_view(true, 340.));
}

#[test]
fn full_view_does_not_flicker_between_the_two_thresholds() {
    let mut full = false;
    let mut changes = 0;
    // Narrowing, then widening, one pixel at a time.
    for room in (250..=400).rev().chain(250..=400) {
        let next = is_full_view(full, room as f32);
        changes += usize::from(next != full);
        full = next;
    }
    assert_eq!(changes, 2);
}

fn entry(id: u64, title: &str) -> Entry {
    Entry {
        id: EntryId(id),
        route: tape_app::Route::Artist(format!("artist:{id}").into()),
        title: title.to_owned(),
        track: None,
    }
}

fn detail_of(id: u64) -> Detail {
    Detail {
        entry: EntryId(id),
        item: DetailViewModel::Artist(tape_app::ArtistViewModel {
            id: format!("artist:{id}").into(),
            name: String::new(),
            files: Default::default(),
            image: None,
            avatar_artwork: None,
            banner: None,
            banner_artwork: None,
            albums: Vec::new(),
            image_size: None,
        }),
    }
}

#[test]
fn the_detail_drawn_is_one_of_the_stack_or_the_one_just_closed() {
    let mut panel = SidePanel {
        stack: vec![entry(1, "A"), entry(2, "B")],
        published: Some(detail_of(2)),
        ..Default::default()
    };
    assert_eq!(panel.drawn().map(|d| d.entry), Some(EntryId(2)));
    assert_eq!(panel.under_title().as_deref(), Some("A"));
    assert_eq!(panel.back_entry(), Some(EntryId(2)));

    // Back: the closed page stays drawn until the one under it arrives, and
    // its Back leads to what is left.
    panel.stack.truncate(1);
    panel.popped = Some(EntryId(2));
    assert_eq!(panel.drawn().map(|d| d.entry), Some(EntryId(2)));
    assert_eq!(panel.under_title().as_deref(), Some("A"));
    // A second Back meanwhile is for the closed page: it does nothing.
    assert_eq!(panel.back_entry(), Some(EntryId(2)));
    // If the uncovered page fails to load, the core clears the detail: Back
    // closes it.
    panel.published = None;
    assert_eq!(panel.back_entry(), Some(EntryId(1)));
    assert_eq!(panel.under_title(), None);
    panel.stack = vec![entry(1, "A"), entry(3, "C")];
    panel.popped = None;
    assert_eq!(panel.under_title().as_deref(), Some("A"));
    panel.published = Some(detail_of(2));

    // The panel closed, then another page opened: the old detail is not drawn.
    panel.stack = vec![entry(3, "C")];
    panel.popped = None;
    assert!(panel.drawn().is_none());
    assert_eq!(panel.back_entry(), Some(EntryId(3)));
    panel.stack.clear();
    panel.published = Some(detail_of(3));
    assert!(panel.drawn().is_none());
}

#[test]
fn a_scroll_handle_is_kept_while_its_entry_is_on_the_stack_or_drawn() {
    let mut panel = SidePanel {
        stack: vec![entry(1, "A")],
        published: Some(detail_of(2)),
        popped: Some(EntryId(2)),
        ..Default::default()
    };
    panel.scrolls.insert(EntryId(1), Default::default());
    panel.scrolls.insert(EntryId(2), Default::default());
    panel.scrolls.insert(EntryId(3), Default::default());
    panel.prune_scrolls();
    let mut kept: Vec<_> = panel.scrolls.keys().map(|id| id.0).collect();
    kept.sort();
    assert_eq!(kept, [1, 2]);

    panel.published = Some(detail_of(1));
    panel.prune_scrolls();
    assert_eq!(panel.scrolls.keys().map(|id| id.0).collect::<Vec<_>>(), [1]);
}
