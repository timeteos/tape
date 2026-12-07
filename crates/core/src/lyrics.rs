//! Embedded track lyrics. Plain text and synchronized cues are independent.

/// Maximum UTF-8 bytes of plain lyrics, or encoded bytes of a complete cue stream.
pub const MAX_LYRICS_BYTES: usize = 8 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LyricTimeUnit {
    Milliseconds,
    /// MPEG audio frame index, as stored by ID3 SYLT.
    MpegFrames,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LyricCue {
    pub timestamp: u32,
    pub text: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TimedLyrics {
    pub unit: LyricTimeUnit,
    pub cues: Vec<LyricCue>,
}

impl TimedLyrics {
    pub fn is_valid(&self) -> bool {
        !self.cues.is_empty()
            && self
                .cues
                .iter()
                .try_fold(1, |size, cue| {
                    // A timestamp and a UTF-8 byte length precede each cue's text.
                    let size = size + 6 + cue.text.len();
                    (size <= MAX_LYRICS_BYTES && !cue.text.contains('\0')).then_some(size)
                })
                .is_some()
    }
}

pub fn valid_lyrics(text: &str) -> bool {
    !text.is_empty() && text.len() <= MAX_LYRICS_BYTES && !text.contains('\0')
}
