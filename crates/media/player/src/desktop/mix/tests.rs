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
        Channels::FRONT_LEFT | Channels::FRONT_RIGHT | Channels::REAR_LEFT | Channels::REAR_RIGHT,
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
