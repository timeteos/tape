//! Warm, muted tones that sit on the tape-black theme, and the darks. No accent.

use crate::rng::Rng;

/// A colour, each channel in `0..=255`.
pub type Rgb = [f32; 3];

const TONES: [&str; 16] = [
    "#C9A46A", "#8C6A4F", "#B7745A", "#6F7D6A", "#9AA59A", "#5E6B7A", "#A79A86", "#D8CBB2",
    "#7A5A6A", "#4F5D4A", "#C2B7A1", "#3D352A", "#E3D9C6", "#2E3A44", "#B4553F", "#D9B48F",
];
const DARKS: [&str; 6] = [
    "#15120E", "#1D1915", "#29241D", "#22262A", "#1E231C", "#2A1F22",
];

fn hex(s: &str) -> Rgb {
    [1, 3, 5].map(|i| u8::from_str_radix(&s[i..i + 2], 16).unwrap_or(0) as f32)
}

/// The dark outline of tiles.
pub fn ink() -> Rgb {
    hex(DARKS[0])
}

fn is_light(c: &Rgb) -> bool {
    c.iter().sum::<f32>() > 3.0 * 110.0
}

/// A tone light enough to read on a dark background.
pub fn light(rng: &mut Rng) -> Rgb {
    lights(rng, 1)[0]
}

/// `n` different light tones.
pub fn lights(rng: &mut Rng, n: usize) -> Vec<Rgb> {
    choose(
        rng,
        TONES.map(hex).into_iter().filter(is_light).collect(),
        n,
    )
}

pub fn dark(rng: &mut Rng) -> Rgb {
    hex(rng.pick(&DARKS))
}

/// `n` different tones.
pub fn palette(rng: &mut Rng, n: usize) -> Vec<Rgb> {
    choose(rng, TONES.map(hex).to_vec(), n)
}

fn choose(rng: &mut Rng, mut pool: Vec<Rgb>, n: usize) -> Vec<Rgb> {
    (0..n.min(pool.len()))
        .map(|_| pool.remove(rng.below(pool.len())))
        .collect()
}

pub fn mix(a: Rgb, b: Rgb, t: f32) -> Rgb {
    [0, 1, 2].map(|i| a[i] + (b[i] - a[i]) * t)
}

/// Hue in degrees, saturation and lightness in percent.
pub fn hsl(h: f32, s: f32, l: f32) -> Rgb {
    let (s, l) = (s / 100.0, l / 100.0);
    let a = s * l.min(1.0 - l);
    let f = |n: f32| {
        let k = (n + h / 30.0) % 12.0;
        (l - a * (k - 3.0).min(9.0 - k).clamp(-1.0, 1.0)) * 255.0
    };
    [f(0.0), f(8.0), f(4.0)]
}
