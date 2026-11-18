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

#[test]
fn track_metadata_columns_follow_their_own_setting() {
    use super::{TrackColumns, TrackSort, track_column_visible};

    let hidden = TrackColumns {
        number: false,
        artist: false,
        album: false,
        year: false,
        duration: false,
    };
    let cases = [
        (
            TrackSort::TrackNumber,
            TrackColumns {
                number: true,
                ..hidden
            },
        ),
        (
            TrackSort::Artist,
            TrackColumns {
                artist: true,
                ..hidden
            },
        ),
        (
            TrackSort::Album,
            TrackColumns {
                album: true,
                ..hidden
            },
        ),
        (
            TrackSort::Year,
            TrackColumns {
                year: true,
                ..hidden
            },
        ),
        (
            TrackSort::Duration,
            TrackColumns {
                duration: true,
                ..hidden
            },
        ),
    ];
    assert!(track_column_visible(hidden, TrackSort::Title));
    for (visible, columns) in cases {
        assert!(track_column_visible(TrackColumns::default(), visible));
        assert!(!track_column_visible(hidden, visible));
        for (key, _) in cases {
            assert_eq!(track_column_visible(columns, key), key == visible);
        }
    }
}
