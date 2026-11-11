use super::*;

fn rows(count: usize) -> Vec<TrackRowViewModel> {
    (0..count)
        .map(|index| TrackRowViewModel {
            id: TrackId(index.to_string()),
            title: String::new(),
            artist: String::new(),
            album: None,
            artwork_path: None,
            duration_ms: None,
            blob: None,
            file: tape_app::FileStatus::Remote,
            reported_on: Vec::new(),
        })
        .collect()
}

fn ids(ids: &[&str]) -> Vec<TrackId> {
    ids.iter().map(|id| TrackId((*id).to_owned())).collect()
}

#[test]
fn a_secondary_click_toggles_a_row_and_a_shift_click_selects_a_range() {
    let rows = rows(5);
    let (selected, anchor) = select(&rows, &[], None, 1, false);
    assert_eq!((selected.clone(), anchor), (ids(&["1"]), Some(1)));
    let (selected, anchor) = select(&rows, &selected, anchor, 3, true);
    assert_eq!((selected.clone(), anchor), (ids(&["1", "2", "3"]), Some(1)));
    let (selected, anchor) = select(&rows, &selected, anchor, 2, false);
    assert_eq!((selected, anchor), (ids(&["1", "3"]), Some(2)));
    // Shift without an anchor toggles.
    assert_eq!(select(&rows, &[], None, 4, true), (ids(&["4"]), Some(4)));
}
