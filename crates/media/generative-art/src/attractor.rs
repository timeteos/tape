//! Clifford strange attractor: x' = sin(a·y) + c·cos(a·x),
//! y' = sin(b·x) + d·cos(b·y). A cloud of points, brighter where denser.
//! Parameters are tried on a short orbit first; those that leave the cloud too
//! small are dropped before the full orbit is drawn.

use crate::canvas::{from_fn, point_count};
use crate::palette::{dark, light, mix};
use crate::rng::Rng;
use tiny_skia::Pixmap;

/// Counts the hits of an orbit on a `side`×`side` grid.
fn orbit(p: [f64; 4], side: usize, points: usize) -> Vec<u32> {
    let [a, b, c, d] = p;
    let (half_x, half_y) = (c.abs() + 1.0, d.abs() + 1.0);
    let mut hits = vec![0u32; side * side];
    let (mut x, mut y) = (0.1, 0.1);
    for _ in 0..points {
        (x, y) = (
            (a * y).sin() + c * (a * x).cos(),
            (b * x).sin() + d * (b * y).cos(),
        );
        let px = ((x / half_x * 0.46 + 0.5) * side as f64).floor();
        let py = ((y / half_y * 0.46 + 0.5) * side as f64).floor();
        if (0.0..side as f64).contains(&px) && (0.0..side as f64).contains(&py) {
            hits[py as usize * side + px as usize] += 1;
        }
    }
    hits
}

pub fn draw(rng: &mut Rng, size: u32) -> Pixmap {
    let (bg, fg) = (dark(rng), light(rng));
    let side = size as usize;
    let mut best = ([0.0; 4], 0);
    for _ in 0..20 {
        let p = [
            -2.0 + rng.f64() * 4.0,
            -2.0 + rng.f64() * 4.0,
            -1.5 + rng.f64() * 3.0,
            -1.5 + rng.f64() * 3.0,
        ];
        let filled = orbit(p, 64, 20_000).iter().filter(|&&h| h > 0).count();
        if filled > best.1 {
            best = (p, filled);
        }
        if filled * 100 > 64 * 64 * 18 {
            break;
        }
    }
    let hits = orbit(best.0, side, point_count(size, 300_000).min(1_000_000));
    let log_max = (*hits.iter().max().unwrap_or(&0) as f32 + 1.0).ln();
    from_fn(size, |x, y| {
        let h = hits[y as usize * side + x as usize] as f32;
        mix(bg, fg, ((h + 1.0).ln() / log_max).powf(0.6))
    })
}
