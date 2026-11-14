use tape_app::{TrackField, TrackValue};

use super::{Change, change, initial_text, is_edited, only_missing, parse};

fn one(value: &str) -> Vec<(Option<String>, usize)> {
    vec![(Some(value.to_owned()), 3)]
}

/// What saving writes for a field once its tracks are read again after a
/// conflict: `typed`/`cleared` before, `after` the new values. Mirrors the
/// form: a field the user edited keeps its text, any other shows `after`.
fn after_reload(
    field: TrackField,
    before: &[(Option<String>, usize)],
    typed: &str,
    cleared: bool,
    after: &[(Option<String>, usize)],
) -> Result<Change, &'static str> {
    if is_edited(field, before, typed, cleared) {
        change(field, after, typed, cleared)
    } else {
        change(field, after, &initial_text(after, 3).0, false)
    }
}

#[test]
fn an_untouched_field_changed_elsewhere_is_not_written_back_after_a_conflict() {
    // Another device changed the title (the conflict) and the year 2000 → 2001.
    assert_eq!(
        after_reload(TrackField::Year, &one("2000"), "2000", false, &one("2001")),
        Ok(Change::Keep)
    );
}

#[test]
fn an_untouched_mixed_field_that_converged_elsewhere_is_not_cleared() {
    let mixed = vec![(Some("1999".to_owned()), 2), (None, 1)];
    assert_eq!(
        after_reload(TrackField::Year, &mixed, "", false, &one("1999")),
        Ok(Change::Keep)
    );
    assert_eq!(
        after_reload(TrackField::Album, &mixed, "", false, &[(None, 3)]),
        Ok(Change::Keep)
    );
}

#[test]
fn the_users_own_edits_stay_after_a_conflict() {
    assert_eq!(
        after_reload(TrackField::Year, &one("2000"), "2005", false, &one("2001")),
        Ok(Change::Set(TrackValue::Year(2005)))
    );
    // Emptied a field with one value.
    assert_eq!(
        after_reload(
            TrackField::Album,
            &one("Kid A"),
            "",
            false,
            &one("Amnesiac")
        ),
        Ok(Change::Clear)
    );
    // Cleared a mixed field that has since converged elsewhere.
    let mixed = vec![(Some("1999".to_owned()), 2), (None, 1)];
    assert_eq!(
        after_reload(TrackField::Year, &mixed, "", true, &one("1999")),
        Ok(Change::Clear)
    );
    // Text not valid yet is the user's too: it stays, still an error.
    assert_eq!(
        after_reload(TrackField::Year, &one("2000"), "20x", false, &one("2001")),
        Err("A whole number above 0")
    );
}

#[test]
fn a_new_cover_goes_where_there_is_none_unless_the_user_chose_all_tracks() {
    // One of three tracks has a cover: by default only the two others.
    assert!(only_missing(1, 3, None));
    // The user's "all tracks" survives a reload that changed nothing else.
    assert!(!only_missing(1, 3, Some(false)));
    // Every track got a cover meanwhile: preserve an explicit "only missing"
    // choice rather than silently overwriting covers delivered by sync.
    assert!(only_missing(3, 3, Some(true)));
    assert!(!only_missing(0, 3, None));
}

#[test]
fn the_same_text_keeps_the_value() {
    assert_eq!(
        change(TrackField::Album, &one("Kid A"), " Kid A ", false),
        Ok(Change::Keep)
    );
    assert_eq!(
        change(TrackField::Year, &one("2000"), "02000", false),
        Ok(Change::Keep)
    );
}

#[test]
fn emptying_a_field_clears_it_unless_required() {
    assert_eq!(
        change(TrackField::Album, &one("Kid A"), "", false),
        Ok(Change::Clear)
    );
    assert_eq!(
        change(TrackField::Title, &one("Idioteque"), "  ", false),
        Err("Required")
    );
    assert_eq!(
        change(TrackField::Album, &[(None, 2)], "", false),
        Ok(Change::Keep)
    );
}

#[test]
fn a_mixed_field_stays_until_typed_into_or_cleared() {
    let mixed = vec![(Some("1999".to_owned()), 2), (None, 1)];
    assert_eq!(
        change(TrackField::Year, &mixed, "", false),
        Ok(Change::Keep)
    );
    assert_eq!(
        change(TrackField::Year, &mixed, "", true),
        Ok(Change::Clear)
    );
    assert_eq!(
        change(TrackField::Year, &mixed, "1999", false),
        Ok(Change::Set(TrackValue::Year(1999)))
    );
}

#[test]
fn numbers_are_whole_and_positive_with_no_range_imposed() {
    assert_eq!(
        parse(TrackField::TrackNumber, "0"),
        Err("A whole number above 0")
    );
    assert_eq!(
        parse(TrackField::DiscNumber, "two"),
        Err("A whole number above 0")
    );
    assert_eq!(parse(TrackField::Year, "1"), Ok(TrackValue::Year(1)));
    assert_eq!(
        parse(TrackField::Year, "12000"),
        Ok(TrackValue::Year(12000))
    );
}
