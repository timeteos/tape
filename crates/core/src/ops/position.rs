//! Ordered byte keys for tracks in a tag (ADR 0001).
use std::fmt;

/// Maximum byte length of an encoded tag position (8-byte whole part plus
/// up to 1,016 fractional bytes, ~8,000 consecutive insertions in one gap).
pub const MAX_POSITION_BYTES: usize = 1_024;

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Position(Vec<u8>);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PositionError {
    InvalidEncoding,
    Overflow,
    InvalidBounds,
}

impl fmt::Display for PositionError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "position: {self:?}")
    }
}
impl std::error::Error for PositionError {}

impl Position {
    pub fn from_bytes(bytes: Vec<u8>) -> Result<Self, PositionError> {
        let position = Self(bytes);
        position.validate()?;
        Ok(position)
    }
    pub fn as_bytes(&self) -> &[u8] {
        &self.0
    }
    pub fn validate(&self) -> Result<(), PositionError> {
        if self.0.len() < 8
            || self.0.len() > MAX_POSITION_BYTES
            || (self.0.len() > 8 && self.0.last() == Some(&0))
        {
            return Err(PositionError::InvalidEncoding);
        }
        Ok(())
    }
    fn whole(&self) -> i64 {
        (u64::from_be_bytes(self.0[..8].try_into().unwrap()) ^ (1 << 63)) as i64
    }
    fn integer(whole: i64) -> Self {
        Self(((whole as u64) ^ (1 << 63)).to_be_bytes().to_vec())
    }
    pub fn first() -> Self {
        Self::integer(0)
    }
    pub fn after(&self) -> Result<Self, PositionError> {
        self.whole()
            .checked_add(1)
            .map(Self::integer)
            .ok_or(PositionError::Overflow)
    }
    pub fn before(&self) -> Result<Self, PositionError> {
        self.whole()
            .checked_sub(1)
            .map(Self::integer)
            .ok_or(PositionError::Overflow)
    }
    pub fn between(a: &Self, b: &Self) -> Result<Self, PositionError> {
        if a >= b {
            return Err(PositionError::InvalidBounds);
        }
        if a.whole() < b.whole() {
            let next = a.after()?;
            if next < *b {
                return Ok(next);
            }
        }
        let mut bytes = a.0[..8].to_vec();
        let mut upper_open = a.whole() != b.whole();
        for i in 8..MAX_POSITION_BYTES {
            let low = u16::from(*a.0.get(i).unwrap_or(&0));
            let high = if upper_open {
                256
            } else {
                u16::from(*b.0.get(i).unwrap_or(&0))
            };
            if high >= low + 2 {
                bytes.push(((low + high) / 2) as u8);
                return Self::from_bytes(bytes);
            }
            bytes.push(low as u8);
            if low < high {
                upper_open = true;
            }
        }
        Err(PositionError::InvalidEncoding)
    }
    pub fn spread(
        lower: Option<&Self>,
        upper: Option<&Self>,
        n: usize,
    ) -> Result<Vec<Self>, PositionError> {
        if n == 0 {
            return Ok(Vec::new());
        }
        match (lower, upper) {
            (Some(a), Some(b)) => {
                let middle = Self::between(a, b)?;
                let left = n / 2;
                let mut result = Self::spread(Some(a), Some(&middle), left)?;
                result.push(middle.clone());
                result.extend(Self::spread(Some(&middle), Some(b), n - left - 1)?);
                Ok(result)
            }
            (_, None) => {
                let mut result = Vec::with_capacity(n);
                let mut next = lower
                    .map(Self::after)
                    .transpose()?
                    .unwrap_or_else(Self::first);
                for i in 0..n {
                    result.push(next.clone());
                    if i + 1 < n {
                        next = next.after()?;
                    }
                }
                Ok(result)
            }
            (None, Some(b)) => {
                let mut result = Vec::with_capacity(n);
                let mut next = b.before()?;
                for i in 0..n {
                    result.push(next.clone());
                    if i + 1 < n {
                        next = next.before()?;
                    }
                }
                result.reverse();
                Ok(result)
            }
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn encoding_order_and_limits() {
        let zero = Position::first();
        assert_eq!(zero.as_bytes(), &[128, 0, 0, 0, 0, 0, 0, 0]);
        let half = Position::from_bytes(vec![128, 0, 0, 0, 0, 0, 0, 0, 128]).unwrap();
        assert!(zero.before().unwrap() < zero && zero < half && half < zero.after().unwrap());
        assert_eq!(half.after().unwrap(), zero.after().unwrap());
        assert_eq!(half.before().unwrap(), zero.before().unwrap());
        let far = zero.after().unwrap().after().unwrap();
        assert_eq!(
            Position::between(&zero, &far).unwrap(),
            zero.after().unwrap()
        );
        assert_eq!(
            Position::integer(i64::MAX).after(),
            Err(PositionError::Overflow)
        );
        assert_eq!(
            Position::integer(i64::MIN).before(),
            Err(PositionError::Overflow)
        );
        assert!(Position::from_bytes(vec![1; 7]).is_err());
        assert!(Position::from_bytes(vec![1; MAX_POSITION_BYTES + 1]).is_err());
        assert!(Position::from_bytes(vec![0; 9]).is_err());
    }
    #[test]
    fn random_and_repeated_insertions_stay_ordered() {
        for repeated in [false, true] {
            let mut list = vec![Position::first(), Position::first().after().unwrap()];
            let mut seed = 53u64;
            for _ in 0..3000 {
                seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1);
                let i = if repeated {
                    1
                } else {
                    seed as usize % (list.len() + 1)
                };
                let p = Position::spread(i.checked_sub(1).map(|j| &list[j]), list.get(i), 1)
                    .unwrap()
                    .remove(0);
                assert!(p.validate().is_ok());
                list.insert(i, p);
            }
            assert!(list.windows(2).all(|p| p[0] < p[1]));
        }
    }
    #[test]
    fn append_and_balanced_spread() {
        let first = Position::first();
        assert!(
            Position::spread(Some(&first), None, 1000)
                .unwrap()
                .iter()
                .all(|p| p.as_bytes().len() == 8)
        );
        let upper = first.after().unwrap();
        let positions = Position::spread(Some(&first), Some(&upper), 1000).unwrap();
        assert!(positions.windows(2).all(|p| p[0] < p[1]));
        let bits = positions
            .iter()
            .map(|p| (p.0.len() - 8) * 8 - p.0.last().unwrap().trailing_zeros() as usize)
            .max();
        assert_eq!(bits, Some(10));
        assert!(
            positions
                .iter()
                .all(|p| p > &first && p < &upper && p.as_bytes().len() <= 10)
        );
    }
}
