use super::*;

#[test]
fn a_column_query_names_the_column_and_boost_of_each_term() {
    assert_eq!(
        query_in("tet", &[("search_album", 2), ("search_credit", 1)]).as_deref(),
        Some(
            r#"search_album:"  t"^2 OR search_credit:"  t"^1 OR search_album:" te"^2 OR search_credit:" te"^1 OR search_album:"tet"^2 OR search_credit:"tet"^1"#
        )
    );
    assert_eq!(query_in("...", &[("search_artist", 1)]), None);
}

#[test]
fn folds_accents_case_and_apostrophes() {
    assert_eq!(words("Björk – Don’t Play"), ["bjork", "dont", "play"]);
    assert_eq!(words("AC/DC"), ["ac", "dc"]);
    assert!(words("!!!").is_empty());
    assert!(words("   ").is_empty());
}

#[test]
fn maps_the_letters_nfkd_keeps() {
    assert_eq!(words("Mø"), ["mo"]);
    assert_eq!(
        words("Ænima Łódź Đorđe Œuvre Straße STRAẞE"),
        ["aenima", "lodz", "dorde", "oeuvre", "strasse", "strasse"]
    );
    assert_eq!(fold("Ǆ ﬁ"), "dz fi");
}

#[test]
fn non_latin_is_kept() {
    assert_eq!(words("宇多田ヒカル"), ["宇多田ヒカル"]);
}

#[test]
fn a_name_is_indexed_as_padded_words() {
    assert_eq!(indexed("Four Tet"), "  four   tet ");
    assert_eq!(indexed(""), "");
}

#[test]
fn a_query_is_its_distinct_start_padded_trigrams() {
    assert_eq!(query("tet").as_deref(), Some(r#""  t" OR " te" OR "tet""#));
    // Both words, no duplicate: `  f`, ` fo`, `fo`... and the shared ones once.
    let q = query("Four Four").unwrap();
    assert_eq!(q, r#""  f" OR " fo" OR "fou" OR "our""#);
    assert_eq!(query("  ...  "), None);
}
