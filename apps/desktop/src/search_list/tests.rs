use super::*;

const FOLDED: [bool; 3] = [false; 3];

fn item(section: Section, index: usize) -> Row {
    Row::Item { section, index }
}

#[test]
fn no_result_has_no_row() {
    assert!(display_rows([0, 0, 0], FOLDED).is_empty());
}

#[test]
fn empty_sections_have_no_header() {
    let rows = display_rows([0, 1, 0], FOLDED);
    assert_eq!(
        rows,
        [Row::Header(Section::Albums), item(Section::Albums, 0)]
    );
}

#[test]
fn a_section_of_five_has_no_show_more_row() {
    let rows = display_rows([5, 0, 0], FOLDED);
    assert_eq!(rows.len(), 6);
    assert!(!rows.iter().any(|r| matches!(r, Row::ShowMore { .. })));
}

#[test]
fn a_longer_section_shows_five_and_how_many_are_left() {
    let rows = display_rows([0, 0, 8], FOLDED);
    assert_eq!(rows.len(), 1 + 5 + 1);
    assert_eq!(rows[0], Row::Header(Section::Tracks));
    assert_eq!(rows[5], item(Section::Tracks, 4));
    assert_eq!(
        rows[6],
        Row::ShowMore {
            section: Section::Tracks,
            hidden: 3
        }
    );
}

#[test]
fn an_expanded_section_shows_everything_and_the_others_stay_folded() {
    let rows = display_rows([7, 0, 7], [false, false, true]);
    let artists = rows
        .iter()
        .filter(|r| {
            matches!(
                r,
                Row::Item {
                    section: Section::Artists,
                    ..
                }
            )
        })
        .count();
    let tracks = rows
        .iter()
        .filter(|r| {
            matches!(
                r,
                Row::Item {
                    section: Section::Tracks,
                    ..
                }
            )
        })
        .count();
    assert_eq!((artists, tracks), (5, 7));
    let more: Vec<_> = rows
        .iter()
        .filter(|r| matches!(r, Row::ShowMore { .. }))
        .collect();
    assert_eq!(
        more,
        [&Row::ShowMore {
            section: Section::Artists,
            hidden: 2
        }]
    );
}

#[test]
fn sections_come_in_order() {
    let rows = display_rows([1, 1, 1], FOLDED);
    let headers: Vec<_> = rows
        .iter()
        .filter_map(|r| match r {
            Row::Header(s) => Some(*s),
            _ => None,
        })
        .collect();
    assert_eq!(headers, Section::ALL);
}

#[test]
fn the_selection_skips_headers_and_wraps() {
    let rows = display_rows([1, 1, 0], FOLDED); // H, a, H, b
    assert_eq!(first_selectable(&rows), Some(1));
    assert_eq!(move_selection(&rows, Some(1), true), Some(3));
    assert_eq!(move_selection(&rows, Some(3), true), Some(1));
    assert_eq!(move_selection(&rows, Some(3), false), Some(1));
    assert_eq!(move_selection(&rows, Some(1), false), Some(3));
}

#[test]
fn the_selection_starts_at_an_end_and_steps_on_show_more_rows() {
    let rows = display_rows([0, 0, 6], FOLDED); // H, 5 items, more
    assert_eq!(move_selection(&rows, None, true), Some(1));
    assert_eq!(move_selection(&rows, None, false), Some(6));
    assert_eq!(move_selection(&rows, Some(5), true), Some(6));
    assert_eq!(move_selection(&[], None, true), None);
    assert_eq!(first_selectable(&[]), None);
}
