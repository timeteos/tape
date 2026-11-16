use super::*;
use tape_app::{SearchAlbumViewModel, SearchArtistViewModel, SearchTrackViewModel};

#[test]
fn the_answer_keeps_its_query_ids_and_order() {
    let view = SearchPaletteViewModel {
        query: "bjo".into(),
        artists: vec![SearchArtistViewModel {
            id: "artist:Björk".into(),
            name: "Björk".into(),
        }],
        albums: vec![SearchAlbumViewModel {
            id: "Björk\0Post".into(),
            title: "Post".into(),
            artist: "Björk".into(),
            artwork_path: Some("/cache/a.jpg".into()),
        }],
        tracks: vec![
            SearchTrackViewModel {
                id: "1:1".into(),
                title: "Army of Me".into(),
                artist: "Björk".into(),
                artist_id: "artist:Björk".into(),
                album_id: "Björk\0Post".into(),
                artwork_path: None,
            },
            SearchTrackViewModel {
                id: "1:2".into(),
                title: "Single".into(),
                artist: "Björk".into(),
                artist_id: "artist:Björk".into(),
                album_id: "unknown-album:single".into(),
                artwork_path: None,
            },
        ],
    };
    let json = serde_json::to_value(SearchDto::from(view)).unwrap();
    assert_eq!(json["query"], "bjo");
    assert_eq!(json["artists"][0]["id"], "artist:Björk");
    assert_eq!(json["albums"][0]["artworkPath"], "/cache/a.jpg");
    assert_eq!(json["tracks"][0]["albumId"], "Björk\0Post");
    assert_eq!(json["tracks"][1]["albumId"], "unknown-album:single");
    assert_eq!(json["tracks"][1]["artistId"], "artist:Björk");
}
