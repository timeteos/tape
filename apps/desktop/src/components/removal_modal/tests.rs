use super::*;
use tape_core::TrackId;

#[test]
fn the_last_copies_are_warned_of_and_still_removed() {
    let plan = RemovalPlan {
        scope_tracks: 10,
        tracks: 10,
        bytes: 46_000_000,
        last_copies: 2,
        playing: None,
    };
    let text = removal_text(&plan, None);
    assert_eq!(
        text.body,
        "Frees 46.0 MB. The tracks stay in the library: you can download them again \
         from another device."
    );
    assert_eq!(
        text.warning.as_deref(),
        Some("2 tracks are only on this device: removing them deletes the last copy.")
    );
    assert_eq!(text.playing, None);
    assert_eq!(text.button.as_deref(), Some("Remove 10 tracks"));
}

#[test]
fn the_track_playing_is_kept_and_not_counted() {
    let plan = RemovalPlan {
        scope_tracks: 1,
        tracks: 1,
        bytes: 5_000_000,
        last_copies: 0,
        playing: Some(TrackId("t".to_owned())),
    };
    let text = removal_text(&plan, Some("La Femme d'Argent"));
    assert!(text.body.starts_with("Frees up to 5.0 MB."));
    assert_eq!(text.warning, None);
    assert_eq!(
        text.playing.as_deref(),
        Some("\"La Femme d'Argent\" is playing; it is kept.")
    );
    // Nothing else to remove.
    assert_eq!(text.button, None);
}

#[test]
fn nothing_here_is_nothing_to_remove() {
    let text = removal_text(&RemovalPlan::default(), None);
    assert_eq!(text.body, "None of its files are on this device.");
    assert_eq!(text.button, None);
}
