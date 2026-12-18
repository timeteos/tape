use super::*;

fn speaker(name: &str) -> Speaker {
    Speaker {
        id: SpeakerId(name.to_owned()),
        name: name.to_owned(),
        address: "192.168.1.2:7000".parse().unwrap(),
    }
}

fn available(speaker: Speaker, selected: bool) -> Row {
    Row::Speaker {
        speaker,
        selected,
        available: true,
    }
}

#[test]
fn this_computer_is_checked_when_no_speaker_is_selected() {
    let found = [speaker("la Chambre"), speaker("Malle Bleue")];
    assert_eq!(
        rows(&found, &[]),
        [
            Row::Computer { checked: true },
            Row::Section,
            available(found[0].clone(), false),
            available(found[1].clone(), false),
        ]
    );
}

#[test]
fn selected_speakers_are_checked_and_a_missing_one_stays_unavailable() {
    let found = [speaker("la Chambre"), speaker("Malle Bleue")];
    let gone = speaker("Salon");
    let selected = [found[1].clone(), gone.clone()];
    assert_eq!(
        rows(&found, &selected),
        [
            Row::Computer { checked: false },
            Row::Section,
            available(found[0].clone(), false),
            available(found[1].clone(), true),
            Row::Speaker {
                speaker: gone,
                selected: true,
                available: false
            },
        ]
    );
}

#[test]
fn without_speakers_the_menu_says_so() {
    assert_eq!(
        rows(&[], &[]),
        [
            Row::Computer { checked: true },
            Row::Section,
            Row::NoneFound
        ]
    );
}

#[test]
fn players_include_reachable_phones_and_keep_a_disconnected_selection() {
    let mut device = tape_app::DeviceViewModel {
        platform: Some(tape_core::ops::DevicePlatform::Android),
        id: "phone".into(),
        name: "Phone".into(),
        peer: "peer".into(),
        this_device: false,
        sync: Default::default(),
    };
    assert!(!offered(&device, None));
    assert!(offered(&device, Some("phone")));
    device.sync.reachability = tape_app::Reachability::Reachable;
    assert!(offered(&device, None));
    device.this_device = true;
    assert!(!offered(&device, None));
}
