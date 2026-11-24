use super::*;
use crate::{default_album_sort, default_track_sort, tag_track_sort};
use tape_core::TrackSortOrder;

#[test]
fn default_envelope_has_a_stable_json_format() {
    // Changing this string means bumping SETTINGS_VERSION.
    assert_eq!(
        DeviceSettings::default().encode().unwrap(),
        r#"{"version":6,"settings":{"theme":"System","row_density":"Comfortable","text_size":"Default","columns":{"number":true,"artist":true,"album":true,"year":true,"duration":true},"rail_side":"Left","sidebar_width":240,"player_file_info":true,"side_panel":false,"side_panel_width":420,"notifications":{"download_errors":true,"now_playing":false},"auto_download_margin_bytes":5000000000,"listings":{},"auto_download_tags":{},"auto_download_libraries":[]}}"#
    );
}

#[test]
fn invalid_stored_sorts_are_ignored_without_losing_other_preferences() {
    let selection = TagSelection::from_sorted_tags(Some(&[TagId("tag".into())]));
    let settings = DeviceSettings {
        theme: crate::ThemeChoice::Dark,
        listings: BTreeMap::from([(
            selection.clone(),
            ListingView {
                kind: Some(ListingKind::Tracks),
                track_sort: Some(tag_track_sort()),
                album_sort: Some(default_album_sort()),
            },
        )]),
        ..DeviceSettings::default()
    };
    let json = settings.encode().unwrap();
    assert_eq!(DeviceSettings::decode(&json), settings);

    let [first, second, third] = default_track_sort();
    let [album, year, _] = default_album_sort();
    for invalid in [
        serde_json::json!([first]),
        serde_json::json!([first, second, third, first]),
        serde_json::json!([first, second, first]),
        serde_json::json!([
            TrackSortOrder::new(TrackSort::TagOrder, false),
            second,
            third
        ]),
        serde_json::json!("artist+,year+,album+"),
    ] {
        let mut value: serde_json::Value = serde_json::from_str(&json).unwrap();
        value["settings"]["listings"][":tag"]["track_sort"] = invalid;
        value["settings"]["listings"][":tag"]["album_sort"] =
            serde_json::json!([album, year, album]);
        let decoded = DeviceSettings::decode(&value.to_string());
        assert_eq!(decoded.theme, settings.theme);
        assert_eq!(
            decoded.listings[&selection],
            ListingView {
                kind: Some(ListingKind::Tracks),
                track_sort: None,
                album_sort: None,
            }
        );
    }
}

#[test]
fn forgetting_a_library_removes_only_its_download_choices() {
    let tag = TagId("tag".into());
    let mut settings = DeviceSettings {
        auto_download_tags: BTreeMap::from([
            ("first".into(), BTreeSet::from([tag.clone()])),
            ("second".into(), BTreeSet::from([tag.clone()])),
        ]),
        auto_download_libraries: BTreeSet::from(["first".into(), "second".into()]),
        ..DeviceSettings::default()
    };
    assert_eq!(
        DeviceSettings::decode(&settings.encode().unwrap()),
        settings
    );
    settings.forget_library(&"first".into());
    assert_eq!(
        settings.auto_download_tags,
        BTreeMap::from([("second".into(), BTreeSet::from([tag]))])
    );
    assert_eq!(
        settings.auto_download_libraries,
        BTreeSet::from(["second".into()])
    );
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
