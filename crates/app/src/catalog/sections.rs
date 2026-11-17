//! The section marks of a listing: where each letter or year starts, for the
//! primary sort key.

use crate::SectionMark;

/// The section of a name: its first character, upper-cased; `#` when it is
/// not a letter (a digit, punctuation, nothing).
pub(crate) fn name_section(name: &str) -> String {
    match name.chars().next() {
        Some(first) if first.is_alphabetic() => first.to_uppercase().collect(),
        _ => "#".to_owned(),
    }
}

/// The section of a year: itself, `—` when unknown.
pub(crate) fn year_section(year: Option<impl ToString>) -> String {
    year.map_or_else(|| "—".to_owned(), |year| year.to_string())
}

/// The marks of sections given in listing order with their numbers of rows:
/// consecutive sections with one label are one.
pub(crate) fn marks(sections: impl IntoIterator<Item = (String, usize)>) -> Vec<SectionMark> {
    let mut marks: Vec<SectionMark> = Vec::new();
    let mut row = 0;
    for (label, count) in sections {
        if count > 0 && marks.last().is_none_or(|last| last.label != label) {
            marks.push(SectionMark { row, label });
        }
        row += count;
    }
    marks
}

/// The marks of rows, each given by its section.
pub(crate) fn row_marks(labels: impl IntoIterator<Item = String>) -> Vec<SectionMark> {
    marks(labels.into_iter().map(|label| (label, 1)))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(row: usize, label: &str) -> SectionMark {
        SectionMark {
            row,
            label: label.into(),
        }
    }

    #[test]
    fn names_are_sectioned_by_their_first_letter() {
        assert_eq!(name_section("cure"), "C");
        assert_eq!(name_section("Émile"), "É");
        assert_eq!(name_section("émile"), "É");
        assert_eq!(name_section("99 problems"), "#");
        assert_eq!(name_section("(intro)"), "#");
        assert_eq!(name_section(""), "#");
    }

    #[test]
    fn years_are_sections_and_unknown_is_a_dash() {
        assert_eq!(year_section(Some(1999)), "1999");
        assert_eq!(year_section(None::<u32>), "—");
    }

    #[test]
    fn counted_sections_with_one_label_merge_and_start_at_their_row() {
        let sections = [("#", 2), ("#", 1), ("A", 3), ("B", 0), ("A", 1), ("C", 4)];
        assert_eq!(
            marks(sections.map(|(label, count)| (label.to_owned(), count))),
            [at(0, "#"), at(3, "A"), at(7, "C")]
        );
    }

    #[test]
    fn rows_make_a_mark_where_their_section_changes() {
        let labels = ["A", "A", "B", "B", "B", "C"].map(String::from);
        assert_eq!(row_marks(labels), [at(0, "A"), at(2, "B"), at(5, "C")]);
        assert!(row_marks([]).is_empty());
    }
}
