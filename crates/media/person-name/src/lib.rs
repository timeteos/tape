//! Suggestions for artist sort names based on credit shape and known forenames.

mod filter;

use filter::{forename_key, probes};
use unicode_normalization::char::is_combining_mark;

static FORENAMES: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/forenames.bloom"));

fn may_contain(key: &str) -> bool {
    probes(key, FORENAMES.len()).all(|(byte, mask)| FORENAMES[byte] & mask != 0)
}

fn known_forename(name: &str) -> bool {
    let key = forename_key(name);
    // These words commonly start stage names despite appearing in birth data.
    if matches!(
        key.as_str(),
        "king" | "lil" | "moon" | "pink" | "prince" | "queen" | "royal" | "young"
    ) {
        return false;
    }
    may_contain(&key) || (key.contains('-') && key.split('-').all(may_contain))
}

/// Suggests a sort name for a two-part, title-cased credit with a likely forename.
/// For hyphenated forenames, each component may match separately.
pub fn suggest_sort_name(credit: &str) -> Option<String> {
    let mut words = credit.split_whitespace();
    let first = words.next()?;
    let last = words.next()?;
    if words.next().is_some()
        || ["the", "a", "an", "and", "of", "feat", "with"]
            .iter()
            .any(|word| first.eq_ignore_ascii_case(word) || last.eq_ignore_ascii_case(word))
        || ![first, last].into_iter().all(|word| {
            word.split(['-', '\'', '’']).all(|part| {
                part.starts_with(char::is_alphabetic)
                    && part
                        .chars()
                        .all(|c| c.is_alphabetic() || is_combining_mark(c))
            }) && word.starts_with(char::is_uppercase)
                && word.chars().any(char::is_lowercase)
        })
    {
        return None;
    }
    known_forename(first).then(|| format!("{last}, {first}"))
}

#[cfg(test)]
mod tests {
    use super::{forename_key, may_contain, suggest_sort_name};

    #[test]
    fn filter_contains_every_listed_key() {
        for name in include_str!("../data/ssa-forenames.txt").lines() {
            let key = forename_key(name.trim());
            assert!(key.is_empty() || may_contain(&key), "missing {name}");
        }
    }

    #[test]
    fn filter_targets_one_percent_on_absent_keys() {
        let positives = (0..100_000)
            .filter(|n| may_contain(&format!("forename-filter-test-{n}")))
            .count();
        assert!((850..=1150).contains(&positives), "{positives} positives");
    }

    #[test]
    fn suggests_unicode_and_hyphenated_names() {
        assert_eq!(
            suggest_sort_name("Édith Piaf").as_deref(),
            Some("Piaf, Édith")
        );
        assert_eq!(
            suggest_sort_name("Jean-Michel Jarre").as_deref(),
            Some("Jarre, Jean-Michel")
        );
    }

    #[test]
    fn requires_a_known_forename_including_each_hyphenated_component() {
        for credit in [
            "Pink Floyd",
            "Daft Punk",
            "Rolling Stones",
            "Jean-Daft Jarre",
        ] {
            assert_eq!(suggest_sort_name(credit), None);
        }
        assert_eq!(
            suggest_sort_name("E\u{301}dith Piaf").as_deref(),
            Some("Piaf, E\u{301}dith")
        );
    }

    #[test]
    fn skips_articles_multipart_names_and_existing_sort_order() {
        for credit in [
            "The Beatles",
            "Ludwig van Beethoven",
            "Piaf, Édith",
            "AC DC",
            "2 Pac",
        ] {
            assert_eq!(suggest_sort_name(credit), None);
        }
    }
}
