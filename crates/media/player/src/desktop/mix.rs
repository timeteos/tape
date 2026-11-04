use symphonia::core::audio::Channels;

/// Maps a source layout to the conventional output layout. Stereo downmix
/// weights are normalized together so full-scale inputs cannot clip.
pub(super) fn mix(frame: &[f32], layout: Channels, out: &mut [f32]) {
    out.fill(0.0);
    if frame.len() == 1 {
        out.fill(frame[0]);
    } else if out.len() == 1 {
        out[0] = frame.iter().sum::<f32>() / frame.len() as f32;
    } else if out.len() == 2 {
        let mut weights = [0.0f32; 2];
        for (channel, value) in layout.iter().zip(frame) {
            let coefficients = match channel {
                Channels::FRONT_LEFT => [1.0, 0.0],
                Channels::FRONT_RIGHT => [0.0, 1.0],
                Channels::FRONT_CENTRE => [std::f32::consts::FRAC_1_SQRT_2; 2],
                Channels::SIDE_LEFT | Channels::REAR_LEFT => [std::f32::consts::FRAC_1_SQRT_2, 0.0],
                Channels::SIDE_RIGHT | Channels::REAR_RIGHT => {
                    [0.0, std::f32::consts::FRAC_1_SQRT_2]
                }
                _ => [0.0, 0.0],
            };
            for ch in 0..2 {
                out[ch] += value * coefficients[ch];
                weights[ch] += coefficients[ch];
            }
        }
        let gain = weights[0].max(weights[1]).max(1.0);
        for value in out {
            *value /= gain;
        }
    } else {
        // CPAL supplies a channel count, not speaker positions. Use the
        // conventional FL, FR, FC, LFE, RL, RR, SL, SR order for output.
        let speakers: &[Channels] = match out.len() {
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
        for (channel, value) in layout.iter().zip(frame) {
            if let Some(index) = speakers.iter().position(|speaker| *speaker == channel)
                && let Some(output) = out.get_mut(index)
            {
                *output = *value;
            }
        }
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
        assert_eq!(surround, [0.2, 0.8, 0.0, 0.0, 0.0, 0.0]);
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
