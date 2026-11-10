//! Small seeded PRNG (splitmix64), so that results never depend on a crate's
//! version.

#[derive(Clone, Debug)]
pub struct Rng(u64);

impl Rng {
    pub fn new(seed: u64) -> Self {
        Rng(seed)
    }

    /// A generator derived from a seed and a label, stable across runs.
    pub fn derive(seed: u64, parts: &[&str]) -> Self {
        let mut h = fnv1a(&seed.to_le_bytes());
        for part in parts {
            h = fnv1a_with(h, part.as_bytes());
            h = fnv1a_with(h, &[0xff]);
        }
        let mut rng = Rng(h);
        rng.next_u64();
        rng
    }

    pub fn next_u64(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    /// Uniform in `0..n` (`n > 0`); the modulo bias is negligible at these sizes.
    pub fn below(&mut self, n: usize) -> usize {
        assert!(n > 0, "below(0)");
        (self.next_u64() % n as u64) as usize
    }

    pub fn choose<'a, T>(&mut self, items: &'a [T]) -> Option<&'a T> {
        if items.is_empty() {
            None
        } else {
            Some(&items[self.below(items.len())])
        }
    }

    /// `k` distinct values of `0..n`, in random order (all of them if `k >= n`).
    pub fn sample(&mut self, n: usize, k: usize) -> Vec<usize> {
        let k = k.min(n);
        let mut pool: Vec<usize> = (0..n).collect();
        for i in 0..k {
            let j = i + self.below(n - i);
            pool.swap(i, j);
        }
        pool.truncate(k);
        pool
    }
}

const FNV_OFFSET: u64 = 0xcbf2_9ce4_8422_2325;

pub fn fnv1a(bytes: &[u8]) -> u64 {
    fnv1a_with(FNV_OFFSET, bytes)
}

pub fn fnv1a_with(mut h: u64, bytes: &[u8]) -> u64 {
    for b in bytes {
        h ^= u64::from(*b);
        h = h.wrapping_mul(0x0000_0100_0000_01b3);
    }
    h
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn same_seed_same_sequence() {
        let mut a = Rng::new(7);
        let mut b = Rng::new(7);
        assert_eq!(a.next_u64(), b.next_u64());
        assert_eq!(a.next_u64(), b.next_u64());
    }

    #[test]
    fn sample_is_distinct_and_bounded() {
        let mut rng = Rng::new(1);
        let mut s = rng.sample(10, 4);
        assert_eq!(s.len(), 4);
        s.sort_unstable();
        s.dedup();
        assert_eq!(s.len(), 4);
        assert!(s.iter().all(|x| *x < 10));
        assert_eq!(rng.sample(3, 10).len(), 3);
        assert!(rng.sample(0, 5).is_empty());
    }

    #[test]
    fn derive_depends_on_every_part() {
        let a = Rng::derive(1, &["x", "y"]).next_u64();
        assert_ne!(a, Rng::derive(2, &["x", "y"]).next_u64());
        assert_ne!(a, Rng::derive(1, &["x", "z"]).next_u64());
        assert_ne!(a, Rng::derive(1, &["xy", ""]).next_u64());
    }
}
