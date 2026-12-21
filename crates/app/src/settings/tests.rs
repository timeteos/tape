use super::*;
use crate::{default_album_sort, default_track_sort, tag_track_sort};
use tape_core::TrackSortOrder;

#[test]
fn default_envelope_has_a_stable_json_format() {
    // Changing this string means bumping SETTINGS_VERSION.
    assert_eq!(
        DeviceSettings::default().encode().unwrap(),
        r#"{"version":4,"settings":{"theme":"System","row_density":"Comfortable","text_size":"Default","columns":{"number":true,"artist":true,"album":true,"year":true,"listens":false,"elo":false,"size":false,"duration":true},"rail_side":"Left","sidebar_width":240,"player_file_info":true,"side_panel":true,"side_panel_width":420,"volume_normalization":true,"duel_local_only":false,"notifications":{"download_errors":true,"now_playing":true},"telemetry":true,"auto_download_margin_bytes":5000000000,"all_music_group_by":"Album","all_music_track_sort":null,"all_music_album_sort":null,"tag_sorts":[],"auto_downloads":{}}}"#
    );
}

#[test]
fn invalid_stored_sorts_are_ignored_without_losing_other_preferences() {
    let settings = DeviceSettings {
        theme: crate::ThemeChoice::Dark,
        all_music_track_sort: Some(default_track_sort()),
        all_music_album_sort: Some(default_album_sort()),
        tag_sorts: BTreeMap::from([(TagSelection::new(vec!["tag".into()]), tag_track_sort())]),
        ..DeviceSettings::default()
    };
    let json = settings.encode().unwrap();
    assert_eq!(DeviceSettings::decode(&json), settings);

    let [first, second, third, fourth] = default_track_sort();
    let [album, year, _] = default_album_sort();
    for invalid in [
        serde_json::json!([first]),
        serde_json::json!([first, second, third]),
        serde_json::json!([first, second, third, first]),
        serde_json::json!([first, second, first]),
        serde_json::json!([
            TrackSortOrder::new(TrackSort::TagOrder, false),
            second,
            third,
            fourth
        ]),
        serde_json::json!("artist+,year+,album+"),
    ] {
        let mut value: serde_json::Value = serde_json::from_str(&json).unwrap();
        value["settings"]["all_music_track_sort"] = invalid.clone();
        value["settings"]["tag_sorts"][0][1] = invalid;
        value["settings"]["all_music_album_sort"] = serde_json::json!([album, year, album]);
        let decoded = DeviceSettings::decode(&value.to_string());
        assert_eq!(decoded.theme, settings.theme);
        assert_eq!(decoded.all_music_track_sort, None);
        assert_eq!(decoded.all_music_album_sort, None);
        assert!(decoded.tag_sorts.is_empty());
    }
}

#[test]
fn forgetting_a_library_removes_only_its_download_choices() {
    let tag = TagId("tag".into());
    let mut settings = DeviceSettings {
        auto_downloads: BTreeMap::from([
            ("first".into(), AutoDownload::All),
            (
                "second".into(),
                AutoDownload::Tags(BTreeSet::from([tag.clone()])),
            ),
        ]),
        ..DeviceSettings::default()
    };
    assert_eq!(
        DeviceSettings::decode(&settings.encode().unwrap()),
        settings
    );
    settings.forget_library(&"first".into());
    assert_eq!(
        settings.auto_downloads,
        BTreeMap::from([("second".into(), AutoDownload::Tags(BTreeSet::from([tag])))])
    );
}

#[test]
fn automatic_downloads_keep_the_whole_library_or_some_tags() {
    let library = LibraryId::from("library");
    let (first, second) = (TagId("first".into()), TagId("second".into()));
    let mut settings = DeviceSettings::default();
    let choice = |settings: &DeviceSettings| settings.auto_downloads.get(&library).cloned();

    settings.set_auto_download_tag(&library, &first, true);
    settings.set_auto_download_tag(&library, &second, true);
    assert_eq!(
        choice(&settings),
        Some(AutoDownload::Tags(BTreeSet::from([
            first.clone(),
            second.clone()
        ])))
    );
    // Turning off a whole library that is not kept leaves the tags.
    settings.set_auto_download_library(&library, false);
    assert!(matches!(choice(&settings), Some(AutoDownload::Tags(_))));

    settings.set_auto_download_library(&library, true);
    assert_eq!(choice(&settings), Some(AutoDownload::All));
    // Every tag is already kept: a tag changes nothing.
    settings.set_auto_download_tag(&library, &first, false);
    assert_eq!(choice(&settings), Some(AutoDownload::All));

    settings.set_auto_download_library(&library, false);
    assert_eq!(choice(&settings), None);
    settings.set_auto_download_tag(&library, &first, true);
    settings.set_auto_download_tag(&library, &first, false);
    // No tag left is no entry, never an empty set.
    assert_eq!(choice(&settings), None);
}

#[test]
fn toggling_the_side_panel_preserves_its_width() {
    let mut settings = DeviceSettings::default();
    settings.apply(DeviceSettingsChange::SetSidePanel(true));
    settings.apply(DeviceSettingsChange::SetSidePanelWidth(510));
    assert!(settings.side_panel);

    settings.apply(DeviceSettingsChange::SetSidePanel(false));
    assert!(!settings.side_panel);
    assert_eq!(settings.side_panel_width, 510);
}

#[test]
fn unreadable_settings_never_turn_telemetry_on() {
    let older = r#"{"version":1,"settings":{"telemetry":false}}"#;
    let decoded = DeviceSettings::decode(older);
    assert!(!decoded.telemetry);
    assert_eq!(decoded.theme, DeviceSettings::default().theme);
    assert!(!DeviceSettings::decode("not json").telemetry);
}
