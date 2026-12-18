use super::*;
use crate::root::TagTarget;
use gpui::{point, px};

fn menu() -> Overlay {
    Overlay::TagPicker(TagPicker {
        target: TagTarget::Track(TrackId("t".to_owned())),
        position: point(px(0.), px(0.)),
    })
}

fn settings() -> Overlay {
    Overlay::Settings(SettingsPage::Appearance)
}

fn names(stack: &[Overlay]) -> Vec<&'static str> {
    stack
        .iter()
        .map(|overlay| match overlay {
            Overlay::Settings(_) => "settings",
            Overlay::Downloads(_) => "downloads",
            Overlay::NoSpace(_) => "no space",
            Overlay::TagPicker(_) => "menu",
            _ => "other",
        })
        .collect()
}

#[test]
fn a_modal_replaces_everything() {
    let mut stack = vec![settings(), Overlay::Settings(SettingsPage::Ranking)];
    let left = push(&mut stack, Overlay::NoSpace(DownloadPlan::default()));
    assert_eq!(names(&stack), ["no space"]);
    assert_eq!(left.len(), 2);
}

#[test]
fn a_menu_never_stays_under_another_overlay() {
    let mut stack = vec![menu()];
    push(&mut stack, settings());
    assert_eq!(names(&stack), ["settings"]);
}

#[test]
fn a_menu_replaces_a_menu_and_opens_over_a_modal() {
    let mut stack = vec![settings(), menu()];
    let left = push(&mut stack, menu());
    assert_eq!(names(&stack), ["settings", "menu"]);
    assert_eq!(left.len(), 1);
}

#[test]
fn the_downloads_popover_opens_over_a_modal_like_a_menu() {
    let mut stack = vec![settings()];
    push(&mut stack, Overlay::Downloads(point(px(0.), px(0.))));
    assert_eq!(names(&stack), ["settings", "downloads"]);
    push(&mut stack, menu());
    assert_eq!(names(&stack), ["settings", "menu"]);
}
