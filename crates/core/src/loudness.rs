//! Loudness of a track and the playback gain that evens it out (ADR 0007).

/// The loudness every album is played at, at most: albums louder than this
/// are attenuated to it, quieter ones are left alone.
const REFERENCE_LUFS: f64 = -18.0;

/// Integrated loudness (EBU R128 / ITU BS.1770) of a track, in hundredths of
/// LUFS: `-1234` is -12.34 LUFS.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Loudness(i16);

impl Loudness {
    /// `None` outside [`Self::MIN_LUFS`]..=[`Self::MAX_LUFS`], and for any
    /// non-finite value (silence is `-inf`): such a value is not real audio,
    /// so it is not a loudness, rather than a clamped one.
    pub fn from_lufs(lufs: f64) -> Option<Self> {
        let hundredths = (lufs * 100.0).round();
        (hundredths >= Self::MIN_HUNDREDTHS.into() && hundredths <= Self::MAX_HUNDREDTHS.into())
            .then_some(Self(hundredths as i16))
    }

    /// Below -70 LUFS is the absolute gate of EBU R128: silence.
    pub const MIN_HUNDREDTHS: i16 = -7000;
    /// Above +10 LUFS cannot be real audio (full-scale square waves sit near 0).
    pub const MAX_HUNDREDTHS: i16 = 1000;

    /// Whether this is a loudness real audio can have: operations from
    /// others are checked with it.
    pub fn is_plausible(self) -> bool {
        (Self::MIN_HUNDREDTHS..=Self::MAX_HUNDREDTHS).contains(&self.0)
    }

    /// The loudness in hundredths of LUFS, as stored.
    pub fn hundredths(self) -> i16 {
        self.0
    }

    pub fn from_hundredths(hundredths: i16) -> Self {
        Self(hundredths)
    }

    pub fn lufs(self) -> f64 {
        f64::from(self.0) / 100.0
    }

    /// The linear factor that brings this loudness down to
    /// [`REFERENCE_LUFS`]; 1.0 if it is already quieter. Never above 1.0, so
    /// it cannot clip.
    pub fn gain(self) -> f64 {
        10f64.powf((REFERENCE_LUFS - self.lufs()).min(0.0) / 20.0)
    }

    /// The loudness a ReplayGain 2.0 track gain (in dB) says: the gain
    /// brings the track to [`REFERENCE_LUFS`]. `None` if not plausible.
    pub fn from_replay_gain(gain_db: f64) -> Option<Self> {
        Self::from_lufs(REFERENCE_LUFS - gain_db)
    }

    /// This loudness as a ReplayGain 2.0 track gain, in dB.
    pub fn replay_gain(self) -> f64 {
        REFERENCE_LUFS - self.lufs()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn non_finite_is_not_a_loudness() {
        assert_eq!(Loudness::from_lufs(f64::NEG_INFINITY), None);
        assert_eq!(Loudness::from_lufs(f64::NAN), None);
        assert_eq!(Loudness::from_lufs(-70.01), None);
        assert_eq!(Loudness::from_lufs(10.01), None);
        assert!(Loudness::from_lufs(-70.0).is_some() && Loudness::from_lufs(10.0).is_some());
        assert_eq!(Loudness::from_lufs(-12.344).unwrap().hundredths(), -1234);
    }

    #[test]
    fn loud_is_attenuated_and_quiet_is_left_alone() {
        let loud = Loudness::from_lufs(-12.0).unwrap();
        assert!((loud.gain() - 10f64.powf(-6.0 / 20.0)).abs() < 1e-9);
        assert_eq!(Loudness::from_lufs(-18.0).unwrap().gain(), 1.0);
        assert_eq!(Loudness::from_lufs(-25.0).unwrap().gain(), 1.0);
    }
}
