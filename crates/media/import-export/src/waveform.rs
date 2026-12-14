//! The waveform of an audio file: how loud it is along its length, for a
//! picture of it that tells where it gets loud or quiet.

use std::io;
use std::path::Path;

use crate::decode::decode;

/// The loudness is measured over windows this long (in seconds), the
/// power of all channels together.
const WINDOW_SECONDS: f64 = 0.05;

/// The waveform of the audio file at `path`: `bars` values from its start to
/// its end, each the loudest window of its stretch, 255 for the loudest of
/// the file. `Err` if the file cannot be opened or read; `Ok(None)` if it
/// cannot be decoded or has no audio.
pub fn waveform(path: &Path, bars: usize) -> io::Result<Option<Vec<u8>>> {
    if bars == 0 {
        return Ok(None);
    }
    let mut windows = Vec::<f32>::new();
    let (mut sum, mut frames, mut window, mut channels) = (0f64, 0usize, 1usize, 1usize);
    let decoded = decode(path, |spec, planes| {
        window = ((f64::from(spec.rate) * WINDOW_SECONDS) as usize).max(1);
        channels = spec.channels.max(1);
        let len = planes.first().map_or(0, |plane| plane.len());
        let mut offset = 0;
        while offset < len {
            let take = (window - frames).min(len - offset);
            for plane in planes {
                for &sample in &plane[offset..offset + take] {
                    let v = f64::from(sample);
                    sum += v * v;
                }
            }
            frames += take;
            offset += take;
            if frames == window {
                windows.push((sum / (window * channels) as f64).sqrt() as f32);
                (sum, frames) = (0., 0);
            }
        }
        true
    })?;
    if frames > 0 {
        windows.push((sum / (frames * channels) as f64).sqrt() as f32);
    }
    if !decoded || windows.is_empty() {
        return Ok(None);
    }
    Ok(Some(bars_of(&windows, bars)))
}

/// `windows` in `bars` stretches, each its loudest, scaled to 255 for the
/// loudest of all.
fn bars_of(windows: &[f32], bars: usize) -> Vec<u8> {
    let loudest: Vec<f32> = (0..bars)
        .map(|bar| {
            let start = bar * windows.len() / bars;
            let end = ((bar + 1) * windows.len() / bars).max(start + 1);
            windows[start.min(windows.len() - 1)..end.min(windows.len())]
                .iter()
                .copied()
                .fold(0., f32::max)
        })
        .collect();
    let top = loudest.iter().copied().fold(0., f32::max);
    loudest
        .iter()
        .map(|value| {
            if top > 0. {
                (value / top * 255.).round() as u8
            } else {
                0
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_bar_is_the_loudest_of_its_stretch() {
        let windows = [0.1, 0.4, 0.2, 0.2, 0.8, 0.1];
        assert_eq!(bars_of(&windows, 3), vec![128, 64, 255]);
    }

    #[test]
    fn more_bars_than_windows_repeat_them() {
        assert_eq!(bars_of(&[0.5, 1.0], 4), vec![128, 128, 255, 255]);
        assert_eq!(bars_of(&[0.0, 0.0], 2), vec![0, 0]);
    }
}
