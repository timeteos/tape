use super::*;
use tape_core::TrackId;

fn tracks(name: &str, count: Option<u32>) -> Confirmation {
    Confirmation {
        deletion: Deletion::Tracks(DownloadScope::Track(TrackId("t".to_owned()))),
        name: name.to_owned(),
        count,
    }
}

#[test]
fn deleting_tracks_says_how_many_and_what_it_costs() {
    let one = tracks("\"Sing\"", Some(1));
    assert_eq!(one.title(), "Delete \"Sing\"?");
    assert_eq!(
        one.body().as_deref(),
        Some(
            "This deletes 1 track from the library on all your devices, and its file on this \
             device. This cannot be undone."
        )
    );
    let many = tracks("3 tracks", Some(3));
    assert_eq!(many.title(), "Delete 3 tracks?");
    assert_eq!(
        many.body().as_deref(),
        Some(
            "This deletes 3 tracks from the library on all your devices, and their files on \
             this device. This cannot be undone."
        )
    );
}

#[test]
fn the_body_waits_for_the_count() {
    assert_eq!(tracks("2 tracks", None).body(), None);
}

#[test]
fn deleting_a_tag_keeps_its_tracks() {
    let tag = Confirmation {
        deletion: Deletion::Tag(TagId("g".to_owned())),
        name: "\"jazz\"".to_owned(),
        count: None,
    };
    assert_eq!(tag.title(), "Delete tag \"jazz\"?");
    assert_eq!(
        tag.body().as_deref(),
        Some("The tag is deleted on all your devices. Its tracks stay in the library.")
    );
}
