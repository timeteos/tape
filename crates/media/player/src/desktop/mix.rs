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
mod tests;
