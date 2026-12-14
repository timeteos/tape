//! Shared by the build script and runtime so each uses the same keys and probes.

use unicode_normalization::{UnicodeNormalization, char::is_combining_mark};

pub fn forename_key(name: &str) -> String {
    name.nfd()
        .filter(|&c| !is_combining_mark(c))
        .map(|c| if c == '’' { '\'' } else { c })
        .flat_map(char::to_lowercase)
        .collect()
}

pub fn probes(key: &str, bytes: usize) -> impl Iterator<Item = (usize, u8)> {
    let digest = blake3::hash(key.as_bytes());
    // Seven independent 32-bit probes at 9.6 bits per key target 1%.
    (0..7).map(move |probe| {
        let start = probe * 4;
        let word = digest.as_bytes()[start..start + 4].try_into().unwrap();
        let bit = (u32::from_le_bytes(word) as usize) % (bytes * 8);
        (bit / 8, 1 << (bit % 8))
    })
}
