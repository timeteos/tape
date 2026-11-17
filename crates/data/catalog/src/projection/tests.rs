use super::*;

#[test]
fn a_leading_article_does_not_sort() {
    for (name, key) in [
        ("The Cure", "cure"),
        ("The The", "the"),
        ("The", "the"),
        ("A", "a"),
        ("A Tribe Called Quest", "tribe called quest"),
        ("L'Impératrice", "impératrice"),
        ("L’Impératrice", "impératrice"),
        ("L'", "l'"),
        ("Les Rita Mitsouko", "rita mitsouko"),
        ("Theatre", "theatre"),
        ("  The  Cure ", "cure"),
        ("Die Ärzte", "ärzte"),
        ("The Les Paul", "les paul"),
        ("İ", "i\u{307}"),
        ("   ", ""),
        ("", ""),
    ] {
        assert_eq!(sort_key(name), key, "{name:?}");
    }
}
