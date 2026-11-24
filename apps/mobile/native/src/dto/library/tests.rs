use super::*;

#[test]
fn the_rail_carries_its_step_and_a_label_for_each_tick() {
    let rail = ListingRail {
        step: 3,
        ticks: vec![
            Some(SortValue::Text("Abba".into())),
            None,
            Some(SortValue::Year(1999)),
            Some(SortValue::Seconds(59)),
            Some(SortValue::Seconds(61)),
            Some(SortValue::Seconds(3_600 + 125)),
        ],
    };
    let dto = RailDto::try_from(&rail).unwrap();
    assert_eq!(dto.step, 3);
    assert_eq!(
        serde_json::to_value(&dto).unwrap(),
        serde_json::json!({
            "step": 3,
            "ticks": ["Abba", null, "1999", "00:59", "01:01", "1:02:05"],
        })
    );
}

#[test]
fn a_listing_view_sends_its_rail() {
    let mut view = tape_app::ArtistsViewModel::default();
    view.window.metadata.rail = ListingRail {
        step: 2,
        ticks: vec![Some(SortValue::Text("A".into()))],
    };
    let dto = ArtistDataDto::try_from(view).unwrap();
    assert_eq!(
        serde_json::to_value(dto.rail).unwrap(),
        serde_json::json!({ "step": 2, "ticks": ["A"] })
    );
}
