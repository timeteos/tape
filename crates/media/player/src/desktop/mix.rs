use symphonia::core::audio::Channels;

/// Maps a source layout without losing unmatched full-range speakers.
/// A common gain bounds the sum of contributions at every output speaker.
pub(super) fn mix(frame: &[f32], layout: Channels, out: &mut [f32]) {
    out.fill(0.0);
    if frame.len() == 1 {
        out.fill(frame[0]);
    } else if out.len() == 1 {
        out[0] = frame.iter().sum::<f32>() / frame.len() as f32;
    } else {
        let speakers = output_speakers(out.len());
        let available = speakers
            .iter()
            .copied()
            .fold(Channels::empty(), |a, b| a | b);
        let mut gain = 1.0f32;
        for (speaker, output) in speakers.iter().zip(out.iter_mut()) {
            let mut sum = 0.0;
            for (channel, sample) in layout.iter().zip(frame) {
                for (target, weight) in route(channel, available) {
                    if target == *speaker {
                        *output += sample * weight;
                        sum += weight;
                    }
                }
            }
            gain = gain.max(sum);
        }
        for value in out {
            *value /= gain;
        }
    }
}

/// CPAL supplies a count rather than speaker positions. Use conventional
/// layouts for that count; extra output channels stay silent.
fn output_speakers(count: usize) -> &'static [Channels] {
    let speakers: &[Channels] = match count {
        3 => &[
            Channels::FRONT_LEFT,
            Channels::FRONT_RIGHT,
            Channels::FRONT_CENTRE,
        ],
        4 => &[
            Channels::FRONT_LEFT,
            Channels::FRONT_RIGHT,
            Channels::REAR_LEFT,
            Channels::REAR_RIGHT,
        ],
        5 => &[
            Channels::FRONT_LEFT,
            Channels::FRONT_RIGHT,
            Channels::FRONT_CENTRE,
            Channels::REAR_LEFT,
            Channels::REAR_RIGHT,
        ],
        7 => &[
            Channels::FRONT_LEFT,
            Channels::FRONT_RIGHT,
            Channels::FRONT_CENTRE,
            Channels::LFE1,
            Channels::REAR_CENTRE,
            Channels::SIDE_LEFT,
            Channels::SIDE_RIGHT,
        ],
        _ => &[
            Channels::FRONT_LEFT,
            Channels::FRONT_RIGHT,
            Channels::FRONT_CENTRE,
            Channels::LFE1,
            Channels::REAR_LEFT,
            Channels::REAR_RIGHT,
            Channels::SIDE_LEFT,
            Channels::SIDE_RIGHT,
        ],
    };
    &speakers[..count.min(speakers.len())]
}

fn route(channel: Channels, available: Channels) -> [(Channels, f32); 2] {
    use Channels as C;
    let single = |speaker| [(speaker, 1.0), (C::empty(), 0.0)];
    let pair = |left, right| {
        [
            (left, std::f32::consts::FRAC_1_SQRT_2),
            (right, std::f32::consts::FRAC_1_SQRT_2),
        ]
    };
    if available.contains(channel) {
        return single(channel);
    }
    match channel {
        C::LFE1 | C::LFE2 if available.count() <= 2 => [(C::empty(), 0.0); 2],
        C::LFE1 | C::LFE2 if available.contains(C::LFE1) => single(C::LFE1),
        C::SIDE_LEFT if available.contains(C::REAR_LEFT) => single(C::REAR_LEFT),
        C::SIDE_RIGHT if available.contains(C::REAR_RIGHT) => single(C::REAR_RIGHT),
        C::REAR_LEFT if available.contains(C::SIDE_LEFT) => single(C::SIDE_LEFT),
        C::REAR_RIGHT if available.contains(C::SIDE_RIGHT) => single(C::SIDE_RIGHT),
        C::REAR_LEFT | C::SIDE_LEFT => [
            (C::FRONT_LEFT, std::f32::consts::FRAC_1_SQRT_2),
            (C::empty(), 0.0),
        ],
        C::REAR_RIGHT | C::SIDE_RIGHT => [
            (C::FRONT_RIGHT, std::f32::consts::FRAC_1_SQRT_2),
            (C::empty(), 0.0),
        ],
        C::REAR_CENTRE if available.contains(C::REAR_LEFT | C::REAR_RIGHT) => {
            pair(C::REAR_LEFT, C::REAR_RIGHT)
        }
        C::REAR_CENTRE if available.contains(C::SIDE_LEFT | C::SIDE_RIGHT) => {
            pair(C::SIDE_LEFT, C::SIDE_RIGHT)
        }
        C::REAR_CENTRE => pair(C::FRONT_LEFT, C::FRONT_RIGHT),
        C::FRONT_LEFT_CENTRE
        | C::TOP_FRONT_LEFT
        | C::TOP_REAR_LEFT
        | C::REAR_LEFT_CENTRE
        | C::FRONT_LEFT_WIDE
        | C::FRONT_LEFT_HIGH => single(C::FRONT_LEFT),
        C::FRONT_RIGHT_CENTRE
        | C::TOP_FRONT_RIGHT
        | C::TOP_REAR_RIGHT
        | C::REAR_RIGHT_CENTRE
        | C::FRONT_RIGHT_WIDE
        | C::FRONT_RIGHT_HIGH => single(C::FRONT_RIGHT),
        _ if available.contains(C::FRONT_CENTRE) => single(C::FRONT_CENTRE),
        _ => pair(C::FRONT_LEFT, C::FRONT_RIGHT),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use symphonia::core::audio::Layout;

    #[test]
    fn mono_stereo_and_matching_speakers() {
        let mut mono = [0.0];
        mix(&[0.2, 0.8], Layout::Stereo.into_channels(), &mut mono);
        assert_eq!(mono, [0.5]);
        let mut stereo = [0.0; 2];
        mix(&[0.2, 0.8], Layout::Stereo.into_channels(), &mut stereo);
        assert_eq!(stereo, [0.2, 0.8]);
        let mut surround = [0.0; 6];
        mix(&[0.3], Channels::FRONT_CENTRE, &mut surround);
        assert_eq!(surround, [0.3; 6]);
        mix(
            &[0.2, 0.8, 0.4],
            Channels::FRONT_LEFT | Channels::FRONT_RIGHT | Channels::SIDE_LEFT,
            &mut surround,
        );
        assert_eq!(surround, [0.2, 0.8, 0.0, 0.0, 0.4, 0.0]);
        mix(
            &[0.4, 0.6],
            Channels::FRONT_CENTRE | Channels::REAR_RIGHT,
            &mut surround,
        );
        assert_eq!(surround, [0.0, 0.0, 0.4, 0.0, 0.0, 0.6]);
        let mut quad = [0.0; 4];
        mix(
            &[0.1, 0.2, 0.3, 0.4],
            Channels::FRONT_LEFT
                | Channels::FRONT_RIGHT
                | Channels::REAR_LEFT
                | Channels::REAR_RIGHT,
            &mut quad,
        );
        assert_eq!(quad, [0.1, 0.2, 0.3, 0.4]);
    }
    #[test]
    fn every_speaker_reaches_the_output_without_clipping() {
        let front =
            Channels::FRONT_LEFT | Channels::FRONT_RIGHT | Channels::FRONT_CENTRE | Channels::LFE1;
        let rear = Channels::REAR_LEFT | Channels::REAR_RIGHT;
        let side = Channels::SIDE_LEFT | Channels::SIDE_RIGHT;
        for layout in [
            front | rear,
            front | side,
            front | rear | side,
            front | Channels::REAR_CENTRE,
            Channels::all(),
        ] {
            for count in [1, 2, 3, 4, 5, 6, 7, 8, 10] {
                for (index, channel) in layout.iter().enumerate() {
                    let mut frame = vec![0.0; layout.count()];
                    frame[index] = 1.0;
                    let mut output = vec![0.0; count];
                    mix(&frame, layout, &mut output);
                    if count <= 2 && channel.intersects(Channels::LFE1 | Channels::LFE2) {
                        continue;
                    }
                    assert!(
                        output.iter().any(|value| *value > 0.0),
                        "{channel:?} lost in {count}-channel output from {layout:?}"
                    );
                }
                for amplitude in [-1.0, 1.0] {
                    let mut output = vec![0.0; count];
                    mix(&vec![amplitude; layout.count()], layout, &mut output);
                    assert!(output.iter().all(|value| value.abs() <= 1.0 + 1e-6));
                }
            }
        }
    }

    #[test]
    fn rear_centre_and_side_surround_use_nearest_speakers() {
        let mut stereo = [0.0; 2];
        let front = Channels::FRONT_LEFT | Channels::FRONT_RIGHT;
        mix(&[0.0, 0.0, 1.0], front | Channels::REAR_CENTRE, &mut stereo);
        let weight = std::f32::consts::FRAC_1_SQRT_2;
        let expected = weight / (1.0 + weight);
        assert_eq!(stereo, [expected; 2]);
        let mut surround = [0.0; 6];
        mix(
            &[0.0, 0.0, 1.0],
            front | Channels::REAR_CENTRE,
            &mut surround,
        );
        assert_eq!(surround, [0.0, 0.0, 0.0, 0.0, weight, weight]);
        mix(
            &[0.0, 0.0, 0.6, 0.8],
            front | Channels::SIDE_LEFT | Channels::SIDE_RIGHT,
            &mut surround,
        );
        assert_eq!(surround, [0.0, 0.0, 0.0, 0.0, 0.6, 0.8]);
        // Rear and side contributions share each rear speaker and its headroom.
        mix(
            &[0.0, 0.0, 0.2, 0.4, 0.6, 0.8],
            front
                | Channels::REAR_LEFT
                | Channels::REAR_RIGHT
                | Channels::SIDE_LEFT
                | Channels::SIDE_RIGHT,
            &mut surround,
        );
        assert_eq!(surround, [0.0, 0.0, 0.0, 0.0, 0.4, 0.6]);
    }

    #[test]
    fn surround_downmix_weights_and_headroom() {
        for surround in [
            Channels::SIDE_LEFT | Channels::SIDE_RIGHT,
            Channels::REAR_LEFT | Channels::REAR_RIGHT,
        ] {
            let layout =
                Layout::Stereo.into_channels() | Channels::FRONT_CENTRE | Channels::LFE1 | surround;
            let gain = 1.0 + 2.0 * std::f32::consts::FRAC_1_SQRT_2;
            for (index, expected) in [
                [1.0, 0.0],
                [0.0, 1.0],
                [std::f32::consts::FRAC_1_SQRT_2; 2],
                [0.0, 0.0],
                [std::f32::consts::FRAC_1_SQRT_2, 0.0],
                [0.0, std::f32::consts::FRAC_1_SQRT_2],
            ]
            .into_iter()
            .enumerate()
            {
                let mut frame = [0.0; 6];
                frame[index] = 1.0;
                let mut out = [0.0; 2];
                mix(&frame, layout, &mut out);
                for ch in 0..2 {
                    assert!((out[ch] - expected[ch] / gain).abs() < 1e-6);
                }
            }
            let mut out = [0.0; 2];
            mix(&[1.0; 6], layout, &mut out);
            assert_eq!(out, [1.0; 2]);
            let mut mono = [0.0];
            mix(&[1.0, 0.0, 0.0, 0.0, 0.0, 0.0], layout, &mut mono);
            assert_eq!(mono, [1.0 / 6.0]);
        }
    }
}
