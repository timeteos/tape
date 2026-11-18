use super::*;
use tape_core::{TrackSort, TrackSortOrder};

#[test]
fn a_key_is_marked_with_its_rank_and_order() {
    let sort = [
        TrackSortOrder::new(TrackSort::Artist, false),
        TrackSortOrder::new(TrackSort::Album, true),
    ];
    assert_eq!(
        sort_mark(&sort, TrackSort::Artist),
        Some(SortMark {
            rank: 1,
            ascending: Some(false)
        })
    );
    assert_eq!(
        sort_mark(&sort, TrackSort::Album),
        Some(SortMark {
            rank: 2,
            ascending: Some(true)
        })
    );
    assert_eq!(sort_mark(&sort, TrackSort::Year), None);
}
