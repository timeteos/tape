use super::*;
use tape_core::{TrackSort, TrackSortOrder};

#[test]
fn a_key_is_marked_with_its_rank_and_order() {
    let sort = [
        TrackSortOrder::new(TrackSort::Artist, false),
        TrackSortOrder::new(TrackSort::Album, true),
    ];
    assert_eq!(
        sort_mark(&sort, TrackSort::Artist),
        Some(SortMark {
            rank: 1,
            ascending: Some(false)
        })
    );
    assert_eq!(
        sort_mark(&sort, TrackSort::Album),
        Some(SortMark {
            rank: 2,
            ascending: Some(true)
        })
    );
    assert_eq!(sort_mark(&sort, TrackSort::Year), None);
}

fn assert_width(column: Option<TrackColumn>, width: f32, x: f32) {
    let column = column.unwrap();
    assert!((column.width.as_f32() - width).abs() < 0.001);
    assert!((column.x.as_f32() - x).abs() < 0.001);
}

#[test]
fn full_header_shrinks_text_in_proportion_to_the_original_flex_bases() {
    let layout = TrackColumnLayout::compute(px(1024.), TrackColumns::default(), px(80.));
    // 1000 inside padding, minus 304 fixed pixels and 56 for gaps.
    let title = 640. * 38. / 90.;
    let album = 640. * 28. / 90.;
    let artist = 640. * 24. / 90.;
    assert_width(Some(layout.leading), 56., 12.);
    assert_width(layout.text[0], title, 76.);
    assert_width(layout.text[1], album, 84. + title);
    assert_width(layout.text[2], artist, 92. + title + album);
    assert_width(layout.text[3], 96., 740.);
    assert_width(layout.text[4], 44., 844.);
    assert!(layout.text[5..8].iter().all(Option::is_none));
    assert_width(Some(layout.tags), 28., 896.);
    assert_width(layout.text[8], 80., 932.);
}

#[test]
fn enabling_listens_column_places_it_between_number_and_tags() {
    let columns = TrackColumns {
        listens: true,
        ..TrackColumns::default()
    };
    let layout = TrackColumnLayout::compute(px(1024.), columns, px(80.));
    // 1000 inside padding, minus 384 fixed pixels and 64 for gaps = 552 flex.
    let title = 552. * 38. / 90.;
    let album = 552. * 28. / 90.;
    let artist = 552. * 24. / 90.;
    assert_width(layout.text[0], title, 76.);
    assert_width(layout.text[1], album, 84. + title);
    assert_width(layout.text[2], artist, 92. + title + album);
    assert_width(layout.text[3], 96., 652.);
    assert_width(layout.text[4], 44., 756.);
    assert_width(layout.text[5], 80., 808.);
    assert_width(Some(layout.tags), 28., 896.);
    assert_width(layout.text[8], 80., 932.);
}

#[test]
fn elo_and_size_follow_listens_before_the_tags() {
    let columns = TrackColumns {
        elo: true,
        size: true,
        ..TrackColumns::default()
    };
    let layout = TrackColumnLayout::compute(px(1024.), columns, px(80.));
    assert!(layout.text[5].is_none());
    assert_width(layout.text[6], 56., 744.);
    assert_width(layout.text[7], 80., 808.);
    assert_width(Some(layout.tags), 28., 896.);
    assert_width(layout.text[8], 80., 932.);
}

#[test]
fn removing_columns_removes_their_width_and_gap() {
    let columns = TrackColumns {
        album: false,
        artist: true,
        year: false,
        number: false,
        listens: false,
        elo: false,
        size: false,
        duration: false,
    };
    let layout = TrackColumnLayout::compute(px(1024.), columns, px(80.));
    // There are 892 flexible pixels. The two columns grow equally from
    // their bases (380 and 240), so each receives 136 extra pixels.
    assert_width(layout.text[0], 516., 76.);
    assert_width(layout.text[2], 376., 600.);
    assert_width(Some(layout.tags), 28., 984.);
    for i in [1, 3, 4, 5, 6, 7, 8] {
        assert!(layout.text[i].is_none());
    }
}

#[test]
fn narrow_rows_keep_fixed_cells_and_clamp_flex_widths_to_zero() {
    let layout = TrackColumnLayout::compute(px(100.), TrackColumns::default(), px(80.));
    assert_width(layout.text[0], 0., 76.);
    assert_width(layout.text[1], 0., 84.);
    assert_width(layout.text[2], 0., 92.);
    assert_width(layout.text[3], 96., 100.);
    assert_width(layout.text[4], 44., 204.);
    assert!(layout.text[5..8].iter().all(Option::is_none));
    assert_width(Some(layout.tags), 28., 256.);
    assert_width(layout.text[8], 80., 292.);
}
