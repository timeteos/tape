use super::*;
use tape_app::{
    SearchAlbumViewModel, SearchArtistViewModel, SearchResultViewModel, SearchTrackViewModel,
};

#[test]
fn the_answer_keeps_its_query_ids_and_order() {
    let view = SearchPaletteViewModel {
        query: "bjo".into(),
        results: vec![
            SearchResultViewModel::Artist(SearchArtistViewModel {
                id: "artist:Björk".into(),
                name: "Björk".into(),
                artwork_path: None,
            }),
            SearchResultViewModel::Album(SearchAlbumViewModel {
                id: "Björk\0Post".into(),
                title: "Post".into(),
                artist: "Björk".into(),
                year: Some(1995),
                artwork_path: Some("/cache/a.jpg".into()),
            }),
            SearchResultViewModel::Track(SearchTrackViewModel {
                id: "1:1".into(),
                title: "Army of Me".into(),
                artist: "Björk".into(),
                artist_id: "artist:Björk".into(),
                album_id: "Björk\0Post".into(),
                album: Some("Post".into()),
                duration_seconds: 234,
                artwork_path: None,
                local: true,
            }),
            SearchResultViewModel::Track(SearchTrackViewModel {
                id: "1:2".into(),
                title: "Single".into(),
                artist: "Björk".into(),
                artist_id: "artist:Björk".into(),
                album_id: "unknown-album:single".into(),
                album: None,
                duration_seconds: 0,
                artwork_path: None,
                local: false,
            }),
        ],
        history: vec![SearchResultViewModel::Artist(SearchArtistViewModel {
            id: "artist:Björk".into(),
            name: "Björk".into(),
            artwork_path: None,
        })],
    };
    let json = serde_json::to_value(SearchDto::from(view)).unwrap();
    assert_eq!(json["query"], "bjo");
    assert_eq!(json["results"][0]["kind"], "artist");
    assert_eq!(json["results"][0]["id"], "artist:Björk");
    assert_eq!(json["results"][1]["kind"], "album");
    assert_eq!(json["results"][1]["year"], 1995);
    assert_eq!(json["results"][1]["artworkPath"], "/cache/a.jpg");
    assert_eq!(json["results"][2]["kind"], "track");
    assert_eq!(json["results"][2]["albumId"], "Björk\0Post");
    assert_eq!(json["results"][2]["album"], "Post");
    assert_eq!(json["results"][2]["durationSeconds"], 234);
    assert_eq!(json["results"][2]["local"], true);
    assert_eq!(json["results"][3]["kind"], "track");
    assert_eq!(json["results"][3]["albumId"], "unknown-album:single");
    assert_eq!(json["results"][3]["artistId"], "artist:Björk");
    assert!(json["results"][3]["album"].is_null());
    assert_eq!(json["results"][3]["durationSeconds"], 0);
    assert_eq!(json["history"][0]["kind"], "artist");
    assert_eq!(json["history"][0]["id"], "artist:Björk");
    assert_eq!(json["history"][0]["name"], "Björk");
}
