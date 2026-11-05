//! The JNI window encoding. Numbers used as identities are strings so no
//! JSON reader can round them through a floating point number.
use crate::Window;
use serde_json::json;

pub(crate) fn encode(window: &Window) -> String {
    json!({
        "seq": window.seq.to_string(),
        "generation": window.generation.to_string(),
        "if_playing": window.if_playing.map(|id| id.to_string()),
        "current": window.current,
        "items": window.items.iter().map(|item| json!({
            "id": item.id.to_string(),
            "path": item.path,
            "title": item.title,
            "artist": item.artist,
            "album": item.album,
            "cover": item.cover,
            "duration_ms": item.duration_ms,
        })).collect::<Vec<_>>(),
    })
    .to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Item;
    use tape_core::ops::TrackId;

    #[test]
    fn identities_and_local_metadata_survive_encoding() {
        let window = Window {
            items: vec![Item {
                id: u64::MAX,
                track: TrackId(tape_core::ops::OpId::new(tape_core::ops::DeviceId(1), 1)),
                path: "/local/a\"雪.wav".into(),
                title: "a\"雪".into(),
                artist: "artist".into(),
                album: Some("album".into()),
                cover: Some("/local/cover.jpg".into()),
                duration_ms: Some(1234),
            }],
            current: 0,
            if_playing: Some(u64::MAX),
            generation: u64::MAX,
            seq: 99,
        };
        let value: serde_json::Value = serde_json::from_str(&encode(&window)).unwrap();
        assert_eq!(value["items"][0]["id"], u64::MAX.to_string());
        assert_eq!(value["if_playing"], u64::MAX.to_string());
        assert_eq!(value["generation"], u64::MAX.to_string());
        assert_eq!(value["items"][0]["path"], "/local/a\"雪.wav");
        assert_eq!(value["items"][0]["cover"], "/local/cover.jpg");
        assert_eq!(value["items"][0]["duration_ms"], 1234);
    }

    #[test]
    fn empty_window_and_no_condition() {
        let value: serde_json::Value = serde_json::from_str(&encode(&Window {
            items: vec![],
            current: 0,
            if_playing: None,
            generation: 0,
            seq: 1,
        }))
        .unwrap();
        assert!(value["if_playing"].is_null());
        assert_eq!(value["items"], json!([]));
    }
}
