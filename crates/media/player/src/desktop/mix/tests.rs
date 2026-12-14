use super::*;

#[test]
fn mono_stereo_and_matching_speakers() {
    let front = Position::FRONT_LEFT | Position::FRONT_RIGHT;
    let mut mono = [0.0];
    mix(&[0.2, 0.8], front, &mut mono);
    assert_eq!(mono, [0.5]);
    let mut stereo = [0.0; 2];
    mix(&[0.2, 0.8], front, &mut stereo);
    assert_eq!(stereo, [0.2, 0.8]);
    let mut surround = [0.0; 6];
    mix(&[0.3], Position::FRONT_CENTER, &mut surround);
    assert_eq!(surround, [0.3; 6]);
    mix(
        &[0.2, 0.8, 0.4],
        Position::FRONT_LEFT | Position::FRONT_RIGHT | Position::SIDE_LEFT,
        &mut surround,
    );
    assert_eq!(surround, [0.2, 0.8, 0.0, 0.0, 0.4, 0.0]);
    mix(
        &[0.4, 0.6],
        Position::FRONT_CENTER | Position::REAR_RIGHT,
        &mut surround,
    );
    assert_eq!(surround, [0.0, 0.0, 0.4, 0.0, 0.0, 0.6]);
    let mut quad = [0.0; 4];
    mix(
        &[0.1, 0.2, 0.3, 0.4],
        Position::FRONT_LEFT | Position::FRONT_RIGHT | Position::REAR_LEFT | Position::REAR_RIGHT,
        &mut quad,
    );
    assert_eq!(quad, [0.1, 0.2, 0.3, 0.4]);
}
#[test]
fn every_speaker_reaches_the_output_without_clipping() {
    let front =
        Position::FRONT_LEFT | Position::FRONT_RIGHT | Position::FRONT_CENTER | Position::LFE1;
    let rear = Position::REAR_LEFT | Position::REAR_RIGHT;
    let side = Position::SIDE_LEFT | Position::SIDE_RIGHT;
    for layout in [
        front | rear,
        front | side,
        front | rear | side,
        front | Position::REAR_CENTER,
        Position::all(),
    ] {
        for count in [1, 2, 3, 4, 5, 6, 7, 8, 10] {
            for (index, channel) in layout.iter().enumerate() {
                let mut frame = vec![0.0; layout.iter().count()];
                frame[index] = 1.0;
                let mut output = vec![0.0; count];
                mix(&frame, layout, &mut output);
                if count <= 2 && channel.intersects(Position::LFE1 | Position::LFE2) {
                    continue;
                }
                assert!(
                    output.iter().any(|value| *value > 0.0),
                    "{channel:?} lost in {count}-channel output from {layout:?}"
                );
            }
            for amplitude in [-1.0, 1.0] {
                let mut output = vec![0.0; count];
                mix(&vec![amplitude; layout.iter().count()], layout, &mut output);
                assert!(output.iter().all(|value| value.abs() <= 1.0 + 1e-6));
            }
        }
    }
}

#[test]
fn rear_centre_and_side_surround_use_nearest_speakers() {
    let mut stereo = [0.0; 2];
    let front = Position::FRONT_LEFT | Position::FRONT_RIGHT;
    mix(&[0.0, 0.0, 1.0], front | Position::REAR_CENTER, &mut stereo);
    let weight = std::f32::consts::FRAC_1_SQRT_2;
    let expected = weight / (1.0 + weight);
    assert_eq!(stereo, [expected; 2]);
    let mut surround = [0.0; 6];
    mix(
        &[0.0, 0.0, 1.0],
        front | Position::REAR_CENTER,
        &mut surround,
    );
    assert_eq!(surround, [0.0, 0.0, 0.0, 0.0, weight, weight]);
    mix(
        &[0.0, 0.0, 0.6, 0.8],
        front | Position::SIDE_LEFT | Position::SIDE_RIGHT,
        &mut surround,
    );
    assert_eq!(surround, [0.0, 0.0, 0.0, 0.0, 0.6, 0.8]);
    // Rear and side contributions share each rear speaker and its headroom.
    mix(
        &[0.0, 0.0, 0.2, 0.4, 0.6, 0.8],
        front
            | Position::REAR_LEFT
            | Position::REAR_RIGHT
            | Position::SIDE_LEFT
            | Position::SIDE_RIGHT,
        &mut surround,
    );
    assert_eq!(surround, [0.0, 0.0, 0.0, 0.0, 0.4, 0.6]);
}

#[test]
fn surround_downmix_weights_and_headroom() {
    let front = Position::FRONT_LEFT | Position::FRONT_RIGHT;
    for surround in [
        Position::SIDE_LEFT | Position::SIDE_RIGHT,
        Position::REAR_LEFT | Position::REAR_RIGHT,
    ] {
        let layout = front | Position::FRONT_CENTER | Position::LFE1 | surround;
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
