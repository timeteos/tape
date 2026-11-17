use super::*;
use crate::{default_album_sort, default_track_sort, tag_track_sort};

fn track(key: TrackSortKey, order: SortOrder) -> SortBy<TrackSortKey> {
    SortBy { key, order }
}

#[test]
fn a_saved_sort_that_cannot_be_read_is_not_one() {
    assert_eq!(
        encode_track_sort(&default_track_sort()),
        "artist+,year+,album+"
    );
    assert_eq!(encode_track_sort(&tag_track_sort()), "tag+,artist+,year+");
    assert_eq!(
        encode_album_sort(&default_album_sort()),
        "artist+,year+,title+"
    );
    let tag_order = [
        track(TrackSortKey::Title, SortOrder::Down),
        track(TrackSortKey::TagOrder, SortOrder::Up),
        track(TrackSortKey::Artist, SortOrder::Up),
    ];
    assert_eq!(encode_track_sort(&tag_order), "title-,tag+,artist+");
    assert_eq!(
        decode_track_sort(&encode_track_sort(&tag_order)),
        Some(tag_order)
    );
    // A tag's order is never reversed.
    assert_eq!(decode_track_sort("tag-,title+,artist+"), None);
    assert_eq!(
        decode_track_sort(&encode_track_sort(&tag_track_sort())),
        Some(tag_track_sort())
    );
    assert_eq!(
        decode_track_sort("artist+,year+,album+"),
        Some(default_track_sort())
    );
    // Three keys, no fewer and no more.
    assert_eq!(decode_track_sort("duration-"), None);
    assert_eq!(decode_track_sort("artist+,year+,album+,track+"), None);
    let albums = [
        SortBy {
            key: AlbumSortKey::Year,
            order: SortOrder::Up,
        },
        SortBy {
            key: AlbumSortKey::Artist,
            order: SortOrder::Down,
        },
        SortBy {
            key: AlbumSortKey::Title,
            order: SortOrder::Up,
        },
    ];
    assert_eq!(decode_album_sort(&encode_album_sort(&albums)), Some(albums));
    assert_eq!(
        decode_album_sort(&encode_album_sort(&default_album_sort())),
        Some(default_album_sort())
    );

    for garbage in [
        "",
        "artist+,year+,nope+",
        "artist,year,album",
        "artist+,year+,artist-",
    ] {
        assert_eq!(decode_track_sort(garbage), None, "{garbage:?}");
    }
    assert_eq!(decode_album_sort("track+"), None);
}
