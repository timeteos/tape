use super::*;
use serde_json::json;

#[test]
fn share_views_reach_the_ui_tagged_by_kind() {
    let sent = |view| serde_json::to_value(ShareDto::from(view)).unwrap();
    assert_eq!(
        sent(ShareView::Inviting {
            code: "ABCD-EFGH-JKMN".into(),
            qr: vec![vec![true, false], vec![false, true]],
            tracks: 12,
            bytes: 342,
            limit: Some("Turn on Bluetooth".into()),
        }),
        json!({
            "kind": "inviting",
            "code": "ABCD-EFGH-JKMN",
            "qr": [[true, false], [false, true]],
            "tracks": 12,
            "bytes": 342,
            "limit": "Turn on Bluetooth",
        })
    );
    assert_eq!(
        sent(ShareView::Preview {
            sender: "Alice".into(),
            tracks: 1,
            bytes: 2,
        }),
        json!({"kind": "preview", "sender": "Alice", "tracks": 1, "bytes": 2})
    );
    assert_eq!(
        sent(ShareView::Failed("no route".into())),
        json!({"kind": "failed", "reason": "no route"})
    );
    assert_eq!(
        sent(ShareView::Connecting { direct: true }),
        json!({"kind": "connecting", "direct": true})
    );
    assert_eq!(sent(ShareView::SameLibrary), json!({"kind": "sameLibrary"}));
    assert_eq!(
        sent(ShareView::Received { skipped: 2 }),
        json!({"kind": "received", "skipped": 2})
    );
}
