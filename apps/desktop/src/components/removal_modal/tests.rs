use super::*;
use tape_core::TrackId;

#[test]
fn the_last_copies_are_warned_of_and_still_removed() {
    let plan = RemovalPlan {
        scope_tracks: 10,
        local_tracks: 10,
        tracks: 10,
        bytes: 46_000_000,
        last_copies: 2,
        auto_kept: 0,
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
        local_tracks: 1,
        tracks: 0,
        bytes: 0,
        last_copies: 0,
        auto_kept: 0,
        playing: Some(TrackId("t".to_owned())),
    };
    let text = removal_text(&plan, Some("La Femme d'Argent"));
    assert_eq!(text.body, "There are no files to remove.");
    assert_eq!(text.warning, None);
    assert_eq!(
        text.playing.as_deref(),
        Some("\"La Femme d'Argent\" is playing; it is kept.")
    );
    // Nothing else to remove.
    assert_eq!(text.button, None);
    assert_eq!(text.auto_kept, None);
}

#[test]
fn tracks_kept_by_a_tag_are_excluded_from_the_confirmation_count() {
    let plan = RemovalPlan {
        scope_tracks: 4,
        tracks: 1,
        bytes: 20_000_000,
        auto_kept: 3,
        ..Default::default()
    };
    let text = removal_text(&plan, None);
    assert!(text.body.starts_with("Frees 20.0 MB."));
    assert_eq!(
        text.auto_kept.as_deref(),
        Some(
            "3 tracks stay on this device because automatic downloads keep them. \
             Change your Downloads settings to remove them."
        )
    );
    assert_eq!(text.button.as_deref(), Some("Remove 1 track"));
}

#[test]
fn a_last_copy_kept_by_a_tag_has_no_warning_or_confirm_button() {
    let text = removal_text(
        &RemovalPlan {
            scope_tracks: 1,
            auto_kept: 1,
            ..Default::default()
        },
        None,
    );
    assert_eq!(text.body, "There are no files to remove.");
    assert_eq!(text.warning, None);
    assert_eq!(text.button, None);
    assert_eq!(
        text.auto_kept.as_deref(),
        Some(
            "1 track stays on this device because automatic downloads keep it. \
             Change your Downloads settings to remove it."
        ),
    );
}

#[test]
fn nothing_here_is_nothing_to_remove() {
    let text = removal_text(&RemovalPlan::default(), None);
    assert_eq!(text.body, "There are no files to remove.");
    assert_eq!(text.button, None);
    assert_eq!(text.auto_kept, None);
}
