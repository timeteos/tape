use super::*;
use crate::root::TagTarget;
use gpui::{point, px};

fn menu() -> Overlay {
    Overlay::TagPicker(TagPicker {
        target: TagTarget::Track(TrackId("t".to_owned())),
        title: "Title".to_owned(),
        position: point(px(0.), px(0.)),
    })
}

fn names(stack: &[Overlay]) -> Vec<&'static str> {
    stack
        .iter()
        .map(|overlay| match overlay {
            Overlay::Settings => "settings",
            Overlay::Downloads => "downloads",
            Overlay::NoSpace(_) => "no space",
            Overlay::TagPicker(_) => "menu",
            _ => "other",
        })
        .collect()
}

#[test]
fn a_modal_replaces_everything() {
    let mut stack = vec![Overlay::Settings, Overlay::Downloads];
    let left = push(&mut stack, Overlay::NoSpace(DownloadPlan::default()));
    assert_eq!(names(&stack), ["no space"]);
    assert_eq!(left.len(), 2);
}

#[test]
fn a_menu_never_stays_under_another_overlay() {
    let mut stack = vec![menu()];
    push(&mut stack, Overlay::Settings);
    assert_eq!(names(&stack), ["settings"]);
}

#[test]
fn a_menu_replaces_a_menu_and_opens_over_a_modal() {
    let mut stack = vec![Overlay::Settings, menu()];
    let left = push(&mut stack, menu());
    assert_eq!(names(&stack), ["settings", "menu"]);
    assert_eq!(left.len(), 1);
}
