//! Pure validation and diff calculation for the Library care track-order screen.

use std::collections::BTreeMap;

use tape_app::{TrackEdit, TrackField, TrackValue};
use tape_core::TrackId;

pub(super) struct RowEvaluation {
    pub(super) disc: Result<Option<u32>, &'static str>,
    pub(super) track: Result<Option<u32>, &'static str>,
    pub(super) dirty: bool,
}

pub(super) struct TrackOrderEvaluation {
    pub(super) rows: Vec<RowEvaluation>,
    pub(super) edits: Vec<TrackEdit>,
    pub(super) valid: bool,
    /// `(effective_disc, track_number)` positions used by more than one track.
    pub(super) duplicate_positions: Vec<(u32, u32)>,
}

pub(super) fn parse_optional_u32(text: &str) -> Result<Option<u32>, &'static str> {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return Ok(None);
    }
    match trimmed.parse::<u32>() {
        Ok(number) if number > 0 => Ok(Some(number)),
        _ => Err("Enter a whole number above 0"),
    }
}

pub(super) fn evaluate_rows(
    loaded: &[(&TrackId, Option<u32>, Option<u32>)],
    inputs: &[(&str, &str)],
) -> TrackOrderEvaluation {
    let mut rows = Vec::with_capacity(inputs.len());
    let mut edits = Vec::new();
    let mut valid = true;
    let mut positions: BTreeMap<(u32, u32), usize> = BTreeMap::new();

    for (&(track_id, current_disc, current_track), &(disc_text, track_text)) in
        loaded.iter().zip(inputs.iter())
    {
        let disc = parse_optional_u32(disc_text);
        let track = parse_optional_u32(track_text);
        let mut dirty = false;

        match disc {
            Ok(parsed) => {
                if parsed != current_disc {
                    dirty = true;
                    edits.push(TrackEdit {
                        track: track_id.clone(),
                        field: TrackField::DiscNumber,
                        before: TrackValue::DiscNumber(current_disc),
                        after: TrackValue::DiscNumber(parsed),
                    });
                }
            }
            Err(_) => valid = false,
        }

        match track {
            Ok(parsed) => {
                if parsed != current_track {
                    dirty = true;
                    edits.push(TrackEdit {
                        track: track_id.clone(),
                        field: TrackField::TrackNumber,
                        before: TrackValue::TrackNumber(current_track),
                        after: TrackValue::TrackNumber(parsed),
                    });
                }
            }
            Err(_) => valid = false,
        }

        if let (Ok(d), Ok(Some(t))) = (disc, track) {
            *positions.entry((d.unwrap_or(1), t)).or_default() += 1;
        }

        rows.push(RowEvaluation { disc, track, dirty });
    }

    let duplicate_positions = positions
        .into_iter()
        .filter(|&(_, count)| count > 1)
        .map(|(pos, _)| pos)
        .collect();

    TrackOrderEvaluation {
        rows,
        edits,
        valid,
        duplicate_positions,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_per_track_edits_for_track_and_disc_numbers() {
        let id1 = TrackId("1".into());
        let id2 = TrackId("2".into());
        let id3 = TrackId("3".into());
        let loaded = vec![
            (&id1, None, None),
            (&id2, Some(1), Some(2)),
            (&id3, Some(1), None),
        ];
        let eval = evaluate_rows(&loaded, &[("1", "1"), ("1", "2"), ("2", "1")]);
        assert!(eval.valid);
        assert!(eval.duplicate_positions.is_empty());
        assert_eq!(
            eval.edits,
            vec![
                TrackEdit {
                    track: id1.clone(),
                    field: TrackField::DiscNumber,
                    before: TrackValue::DiscNumber(None),
                    after: TrackValue::DiscNumber(Some(1)),
                },
                TrackEdit {
                    track: id1,
                    field: TrackField::TrackNumber,
                    before: TrackValue::TrackNumber(None),
                    after: TrackValue::TrackNumber(Some(1)),
                },
                TrackEdit {
                    track: id3.clone(),
                    field: TrackField::DiscNumber,
                    before: TrackValue::DiscNumber(Some(1)),
                    after: TrackValue::DiscNumber(Some(2)),
                },
                TrackEdit {
                    track: id3,
                    field: TrackField::TrackNumber,
                    before: TrackValue::TrackNumber(None),
                    after: TrackValue::TrackNumber(Some(1)),
                },
            ]
        );
    }

    #[test]
    fn rejects_zero_or_non_numeric_and_flags_duplicate_positions() {
        let id1 = TrackId("1".into());
        let id2 = TrackId("2".into());
        let loaded = vec![(&id1, None, None), (&id2, None, None)];
        let bad = evaluate_rows(&loaded, &[("", "0"), ("", "abc")]);
        assert!(!bad.valid);

        let dup = evaluate_rows(&loaded, &[("", "3"), ("1", "3")]);
        assert!(dup.valid);
        assert_eq!(dup.duplicate_positions, vec![(1, 3)]);
    }
}
