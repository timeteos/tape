use super::*;
use crate::{default_album_sort, default_track_sort, tag_track_sort};
use tape_core::TrackSortOrder;

#[test]
fn persisted_sorts_round_trip_and_reject_invalid_orders() {
    let track_sort = tag_track_sort();
    let text = serde_json::to_string(&track_sort).unwrap();
    assert_eq!(decode_track_sort(&text), Some(track_sort));
    let album_sort = default_album_sort();
    let text = serde_json::to_string(&album_sort).unwrap();
    assert_eq!(decode_sort(&text), Some(album_sort));

    let [first, second, third] = default_track_sort();
    for invalid in [
        serde_json::to_string(&[first]).unwrap(),
        serde_json::to_string(&[first, second, third, first]).unwrap(),
        serde_json::to_string(&[first, second, first]).unwrap(),
        serde_json::to_string(&[
            TrackSortOrder::new(TrackSort::TagOrder, false),
            second,
            third,
        ])
        .unwrap(),
        "artist+,year+,album+".to_owned(),
    ] {
        assert_eq!(decode_track_sort(&invalid), None, "{invalid}");
    }
}
