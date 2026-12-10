//! Fractal flame (Draves): a few random affine maps, each bent by non-linear
//! variations, played as a chaos game. Log-density colouring, optional
//! rotational symmetry. Settings are tried on a short game first; those that
//! leave the picture too sparse are dropped before the full game is played.

use crate::canvas::{from_fn, point_count};
use crate::palette::{Rgb, dark, lights, mix};
use crate::rng::Rng;
use std::f64::consts::PI;
use tiny_skia::Pixmap;

const VARIATIONS: usize = 9;

fn sin(x: f64) -> f64 {
    x.sin()
}

fn cos(x: f64) -> f64 {
    x.cos()
}

fn variation(k: usize, x: f64, y: f64) -> (f64, f64) {
    let r2 = x * x + y * y;
    let r = r2.sqrt() + 1e-9;
    let t = y.atan2(x);
    match k {
        0 => (x, y),
        1 => (sin(x), sin(y)),
        2 => (x / (r2 + 1e-9), y / (r2 + 1e-9)),
        3 => (x * sin(r2) - y * cos(r2), x * cos(r2) + y * sin(r2)),
        4 => ((x - y) * (x + y) / r, 2.0 * x * y / r),
        5 => (t / PI, r - 1.0),
        6 => (r * sin(t + r), r * cos(t - r)),
        7 => (sin(t) / r, r * cos(t)),
        _ => (t / PI * sin(PI * r), t / PI * cos(PI * r)),
    }
}

struct Map {
    affine: [f64; 6],
    v: usize,
    w: usize,
    mix: f64,
    colour: usize,
}

/// What a game is played with, apart from the grid.
struct Setup {
    maps: Vec<Map>,
    symmetry: usize,
    /// Fraction of the side the picture spans.
    scale: f64,
}

struct Game {
    hits: Vec<u32>,
    colours: Vec<Rgb>,
}

fn play(rng: &mut Rng, setup: &Setup, pal: &[Rgb], side: usize, points: usize) -> Game {
    let scale = side as f64 * setup.scale;
    let symmetry = setup.symmetry;
    let mut hits = vec![0u32; side * side];
    let mut colours = vec![[0.0; 3]; side * side];
    let (mut x, mut y, mut colour) = (rng.f64(), rng.f64(), [0.0; 3]);
    for i in 0..points {
        let m = &setup.maps[rng.below(setup.maps.len())];
        let [a, b, c, d, e, f] = m.affine;
        let (ax, ay) = (a * x + b * y + c, d * x + e * y + f);
        let (p, q) = (variation(m.v, ax, ay), variation(m.w, ax, ay));
        (x, y) = (
            p.0 * m.mix + q.0 * (1.0 - m.mix),
            p.1 * m.mix + q.1 * (1.0 - m.mix),
        );
        if !(x.abs() <= 1e3 && y.abs() <= 1e3) {
            (x, y) = (rng.f64(), rng.f64());
            continue;
        }
        colour = mix(colour, pal[m.colour], 0.5);
        if i < 20 {
            continue;
        }
        let turn = rng.below(symmetry) as f64 * 2.0 * PI / symmetry as f64;
        let (cs, sn) = (cos(turn), sin(turn));
        let (px, py) = ((x * cs - y * sn) * scale, (x * sn + y * cs) * scale);
        let (px, py) = (
            (side as f64 / 2.0 + px).floor(),
            (side as f64 / 2.0 + py).floor(),
        );
        if (0.0..side as f64).contains(&px) && (0.0..side as f64).contains(&py) {
            let k = py as usize * side + px as usize;
            hits[k] += 1;
            for ch in 0..3 {
                colours[k][ch] += colour[ch];
            }
        }
    }
    Game { hits, colours }
}

pub fn draw(rng: &mut Rng, size: u32) -> Pixmap {
    let bg = dark(rng);
    let pal = lights(rng, 3);
    let side = size as usize;
    let mut best: Option<(usize, Setup)> = None;
    for _ in 0..8 {
        let setup = Setup {
            maps: (0..2 + rng.below(3))
                .map(|k| Map {
                    affine: [0; 6].map(|_| rng.f64() * 2.0 - 1.0),
                    v: rng.below(VARIATIONS),
                    w: rng.below(VARIATIONS),
                    mix: rng.f64(),
                    colour: k % 3,
                })
                .collect(),
            symmetry: 1 + rng.below(4),
            scale: 0.18 + rng.f64() * 0.12,
        };
        let trial = play(rng, &setup, &pal, 64, 20_000);
        let filled = trial.hits.iter().filter(|&&h| h > 0).count();
        let done = filled * 100 > 64 * 64 * 20;
        if best.as_ref().is_none_or(|(most, _)| filled > *most) {
            best = Some((filled, setup));
        }
        if done {
            break;
        }
    }
    let setup = best.expect("one setup was tried").1;
    let Game { hits, colours } = play(rng, &setup, &pal, side, point_count(size, 220_000));
    let log_max = (*hits.iter().max().unwrap_or(&0) as f32 + 1.0).ln();
    from_fn(size, |x, y| {
        let k = y as usize * side + x as usize;
        if hits[k] == 0 {
            return bg;
        }
        let h = hits[k] as f32;
        let average = colours[k].map(|v| v / h);
        mix(bg, average, ((h + 1.0).ln() / log_max).powf(0.45))
    })
}
