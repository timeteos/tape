use super::*;

#[test]
fn a_code_is_read_whatever_separates_its_characters() {
    let code = Some("ABCD1234WXYZ".to_owned());
    assert_eq!(share_code("ABCD-1234-WXYZ"), code);
    assert_eq!(share_code(" abcd 1234 wxyz "), code);
    assert_eq!(share_code("abcd1234wxyz"), code);
    assert_eq!(share_code("ABCD-1234-WXY"), None);
    assert_eq!(share_code("ABCD-1234-WXYZ0"), None);
    assert_eq!(share_code(""), None);
}

#[test]
fn dark_modules_are_drawn_in_runs() {
    assert_eq!(
        dark_runs(&[true, true, false, true, false, false, true]),
        [(0, 2), (3, 4), (6, 7)]
    );
    assert!(dark_runs(&[false, false]).is_empty());
    assert!(dark_runs(&[]).is_empty());
}

#[test]
fn closing_ends_the_share_except_while_files_move() {
    let offer = ShareOffer {
        title: "Summer".to_owned(),
        subtitle: None,
        cover: None,
        tracks: 1,
        bytes: 2,
    };
    let preview = ShareView::Preview {
        sender: "Alice".to_owned(),
        offer: offer.clone(),
    };
    let moving = ShareView::Transferring { done: 1, offer };
    for pending in [ShareView::Preparing, ShareView::Connecting { direct: true }] {
        assert!(matches!(
            closing_command(&pending),
            Some(ShareCommand::Close)
        ));
        assert!(!is_finished(&pending));
    }
    assert!(matches!(
        closing_command(&preview),
        Some(ShareCommand::Decline)
    ));
    assert!(closing_command(&moving).is_none());
    assert!(!is_finished(&moving));
    for finished in [
        ShareView::Sent { skipped: 0 },
        ShareView::Received { skipped: 1 },
        ShareView::Declined,
        ShareView::SameLibrary,
        ShareView::Failed("no route".to_owned()),
    ] {
        assert!(is_finished(&finished));
    }
}
