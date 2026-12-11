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

#[test]
fn list_lengths_round_up_to_a_few_shapes() {
    for (count, shape) in [
        (1, 1),
        (2, 2),
        (3, 4),
        (5, 8),
        (512, 512),
        (513, 900),
        (900, 900),
    ] {
        assert_eq!(shape_len(count), shape, "{count}");
    }
    let blobs = [BlobId([1; 32]), BlobId([2; 32]), BlobId([3; 32])];
    let keys: Vec<_> = padded_blob_keys(&blobs).collect();
    assert_eq!(keys.len(), 4);
    assert_eq!(keys[2], keys[3]);
}
