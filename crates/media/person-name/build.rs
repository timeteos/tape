#[path = "src/filter.rs"]
mod filter;

use std::{collections::HashSet, env, fs, path::PathBuf};

fn main() {
    const SOURCE: &str = "data/ssa-forenames.txt";
    println!("cargo:rerun-if-changed={SOURCE}");
    println!("cargo:rerun-if-changed=src/filter.rs");

    let names = fs::read_to_string(SOURCE).expect("read forename list");
    let keys: HashSet<_> = names
        .lines()
        .map(|name| filter::forename_key(name.trim()))
        .filter(|key| !key.is_empty())
        .collect();
    assert!(!keys.is_empty(), "forename list is empty");
    // 9.6 bits per key, rounded up to a whole byte.
    let mut bits = vec![0; (keys.len() * 6).div_ceil(5)];
    for key in keys {
        for (byte, mask) in filter::probes(&key, bits.len()) {
            bits[byte] |= mask;
        }
    }
    let out = PathBuf::from(env::var_os("OUT_DIR").expect("Cargo sets OUT_DIR"));
    fs::write(out.join("forenames.bloom"), bits).expect("write forename Bloom filter");
}
