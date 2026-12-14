//! A permutation of `0..len` computed index by index (a Feistel network,
//! with cycle-walking to stay below `len`): shuffling a list without
//! writing the shuffled list.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct FeistelPermutation {
    len: usize,
    seed: u64,
    bits: u32,
}

impl FeistelPermutation {
    pub fn new(len: usize, seed: u64) -> Self {
        let bits = next_power_of_four_bits(len.max(1) as u64);
        Self { len, seed, bits }
    }

    #[cfg(test)]
    pub fn len(&self) -> usize {
        self.len
    }

    pub fn permute(&self, index: usize) -> usize {
        assert!(
            index < self.len.max(1),
            "feistel permutation index out of bounds"
        );

        if self.len <= 1 {
            return 0;
        }

        let domain_len = 1_u64 << self.bits;
        let half_bits = self.bits / 2;
        let half_mask = (1_u64 << half_bits) - 1;
        let mut value = index as u64;

        loop {
            let mut left = value >> half_bits;
            let mut right = value & half_mask;

            for round in 0..4_u64 {
                let f = feistel_round(right, self.seed, round) & half_mask;
                let next_left = right;
                let next_right = left ^ f;
                left = next_left;
                right = next_right;
            }

            let candidate = ((left << half_bits) | right) % domain_len;
            if candidate < self.len as u64 {
                return candidate as usize;
            }
            value = candidate;
        }
    }
}

fn next_power_of_four_bits(len: u64) -> u32 {
    let mut bits = 0;
    let mut domain = 1_u64;
    while domain < len {
        domain <<= 2;
        bits += 2;
    }
    bits.max(2)
}

fn feistel_round(value: u64, seed: u64, round: u64) -> u64 {
    let mixed = value
        ^ seed.rotate_left((round as u32) * 7)
        ^ (0x9E37_79B9_7F4A_7C15_u64.wrapping_mul(round + 1));
    let mixed = mixed ^ (mixed >> 30);
    let mixed = mixed.wrapping_mul(0xBF58_476D_1CE4_E5B9);
    let mixed = mixed ^ (mixed >> 27);
    let mixed = mixed.wrapping_mul(0x94D0_49BB_1331_11EB);
    mixed ^ (mixed >> 31)
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use super::FeistelPermutation;

    #[test]
    fn permutes_single_value_domain() {
        let permutation = FeistelPermutation::new(1, 42);
        assert_eq!(permutation.permute(0), 0);
    }

    #[test]
    fn permutes_every_index_once() {
        let permutation = FeistelPermutation::new(17, 1234);
        let permuted = (0..permutation.len())
            .map(|index| permutation.permute(index))
            .collect::<Vec<_>>();
        let unique = permuted.iter().copied().collect::<BTreeSet<_>>();

        assert_eq!(permuted.len(), permutation.len());
        assert_eq!(unique.len(), permutation.len());
        assert!(unique.contains(&0));
        assert!(unique.contains(&(permutation.len() - 1)));
    }
}
