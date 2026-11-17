use super::*;
use tape_app::TrackSortKey;

#[test]
fn a_key_is_marked_with_its_rank_and_order() {
    let sort = [
        SortBy {
            key: TrackSortKey::Artist,
            order: SortOrder::Down,
        },
        SortBy {
            key: TrackSortKey::Album,
            order: SortOrder::Up,
        },
    ];
    assert_eq!(
        sort_mark(&sort, TrackSortKey::Artist),
        Some(SortMark {
            rank: 1,
            order: Some(SortOrder::Down)
        })
    );
    assert_eq!(
        sort_mark(&sort, TrackSortKey::Album),
        Some(SortMark {
            rank: 2,
            order: Some(SortOrder::Up)
        })
    );
    assert_eq!(sort_mark(&sort, TrackSortKey::Year), None);
}
