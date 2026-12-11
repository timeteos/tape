use tape_app::{TrackField, TrackValue};

use super::{
    Change, CoverKind, change, cover_assignments, discs, initial_text, is_edited, only_missing,
    parse,
};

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
        Ok(Change::Set(TrackValue::Year(Some(2005))))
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
        Ok(Change::Set(TrackValue::Year(Some(1999))))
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
    assert_eq!(parse(TrackField::Year, "1"), Ok(TrackValue::Year(Some(1))));
    assert_eq!(
        parse(TrackField::Year, "12000"),
        Ok(TrackValue::Year(Some(12000)))
    );
    assert_eq!(parse(TrackField::Album, "  "), Ok(TrackValue::Album(None)));
}

/// Two tracks on disc 1, one with a cover, and one on disc 2 without.
const TRACKS: [(Option<u32>, bool); 3] = [(Some(1), true), (Some(1), false), (Some(2), false)];

fn discs_with(first: CoverKind, second: CoverKind) -> [(Option<u32>, CoverKind); 2] {
    [(Some(1), first), (Some(2), second)]
}

#[test]
fn an_album_wide_cover_goes_to_every_track() {
    let keep = discs_with(CoverKind::Keep, CoverKind::Keep);
    assert_eq!(
        cover_assignments(&TRACKS, CoverKind::Set, &keep, false),
        [(None, vec![0, 1, 2])]
    );
    assert_eq!(
        cover_assignments(&TRACKS, CoverKind::Clear, &keep, false),
        [(None, vec![0, 1, 2])]
    );
    assert!(cover_assignments(&TRACKS, CoverKind::Keep, &keep, false).is_empty());
}

#[test]
fn a_disc_cover_overrides_the_album_wide_one_for_its_tracks() {
    let discs = discs_with(CoverKind::Keep, CoverKind::Set);
    assert_eq!(
        cover_assignments(&TRACKS, CoverKind::Set, &discs, false),
        [(None, vec![0, 1]), (Some(1), vec![2])]
    );
    // Alone, a disc cover leaves the other tracks as they are.
    assert_eq!(
        cover_assignments(&TRACKS, CoverKind::Keep, &discs, false),
        [(Some(1), vec![2])]
    );
    let discs = discs_with(CoverKind::Clear, CoverKind::Keep);
    assert_eq!(
        cover_assignments(&TRACKS, CoverKind::Set, &discs, false),
        [(None, vec![2]), (Some(0), vec![0, 1])]
    );
}

#[test]
fn only_missing_limits_the_album_wide_image_and_not_a_disc_cover() {
    let discs = discs_with(CoverKind::Set, CoverKind::Keep);
    // Disc 1 is overridden: the album-wide image goes to disc 2's track.
    assert_eq!(
        cover_assignments(&TRACKS, CoverKind::Set, &discs, true),
        [(None, vec![2]), (Some(0), vec![0, 1])]
    );
    let keep = discs_with(CoverKind::Keep, CoverKind::Keep);
    assert_eq!(
        cover_assignments(&TRACKS, CoverKind::Set, &keep, true),
        [(None, vec![1, 2])]
    );
    // A Clear is not limited, and a draft left without tracks is dropped.
    assert_eq!(
        cover_assignments(&TRACKS, CoverKind::Clear, &keep, true),
        [(None, vec![0, 1, 2])]
    );
    let all = discs_with(CoverKind::Set, CoverKind::Set);
    assert_eq!(
        cover_assignments(&TRACKS, CoverKind::Set, &all, true),
        [(Some(0), vec![0, 1]), (Some(1), vec![2])]
    );
}

#[test]
fn discs_need_at_least_two_and_come_in_order() {
    assert!(discs([Some(1), Some(1)]).is_empty());
    assert!(discs([]).is_empty());
    assert_eq!(
        discs([Some(2), None, Some(1), Some(2)]),
        [None, Some(1), Some(2)]
    );
}

#[test]
fn sort_names_support_mixed_values_setting_and_return_to_automatic() {
    for (field, value) in [
        (
            TrackField::ArtistSortName,
            TrackValue::ArtistSortName(Some("Bowie, David".into())),
        ),
        (
            TrackField::AlbumArtistSortName,
            TrackValue::AlbumArtistSortName(Some("Bowie, David".into())),
        ),
    ] {
        let mixed = vec![(Some("Bowie, David".into()), 2), (None, 1)];
        assert_eq!(change(field, &mixed, "", false), Ok(Change::Keep));
        assert_eq!(change(field, &mixed, "", true), Ok(Change::Clear));
        assert_eq!(
            change(field, &mixed, " Bowie, David ", false),
            Ok(Change::Set(value))
        );
        assert_eq!(
            change(field, &one("Bowie, David"), "", false),
            Ok(Change::Clear)
        );
    }
}
