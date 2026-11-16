use super::*;
use crate::{DEFAULT_ALBUM_SORT, DEFAULT_TRACK_SORT, TAG_TRACK_SORT};

#[test]
fn a_saved_sort_that_cannot_be_read_is_not_one() {
    assert_eq!(
        encode_track_sort(&DEFAULT_TRACK_SORT),
        "artist+,year+,album+,track+"
    );
    assert_eq!(
        encode_track_sort(&TAG_TRACK_SORT),
        "tag+,artist+,year+,album+"
    );
    let tag_order = [
        TrackSortAttribute::Title(SortOrder::Down),
        TrackSortAttribute::TagOrder,
        TrackSortAttribute::Artist(SortOrder::Up),
        TrackSortAttribute::Year(SortOrder::Up),
    ];
    assert_eq!(encode_track_sort(&tag_order), "title-,tag+,artist+,year+");
    assert_eq!(
        decode_track_sort(&encode_track_sort(&tag_order)),
        Some(tag_order)
    );
    // A tag's order is never reversed.
    assert_eq!(decode_track_sort("tag-,title+,artist+,year+"), None);
    assert_eq!(
        decode_track_sort(&encode_track_sort(&TAG_TRACK_SORT)),
        Some(TAG_TRACK_SORT)
    );
    assert_eq!(
        decode_track_sort("artist+,year+,album+,track+"),
        Some(DEFAULT_TRACK_SORT)
    );
    let albums = [
        AlbumSortAttribute::Year(SortOrder::Up),
        AlbumSortAttribute::Artist(SortOrder::Down),
    ];
    assert_eq!(decode_album_sort(&encode_album_sort(&albums)), Some(albums));
    assert_eq!(
        decode_album_sort(&encode_album_sort(&DEFAULT_ALBUM_SORT)),
        Some(DEFAULT_ALBUM_SORT)
    );

    for garbage in [
        "",
        "artist+,year+,album+",
        "artist+,year+,album+,nope+",
        "artist,year,album,track",
    ] {
        assert_eq!(decode_track_sort(garbage), None, "{garbage:?}");
    }
    assert_eq!(decode_album_sort("year+"), None);
}
