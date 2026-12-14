//! Harmonograph: two damped pendulums drawing on paper, that is sums of
//! decaying sines with near-whole frequency ratios.

use crate::canvas::Canvas;
use crate::palette::{dark, light};
use crate::rng::Rng;
use std::f64::consts::TAU;
use tiny_skia::Pixmap;

pub fn draw(rng: &mut Rng, size: u32) -> Pixmap {
    let mut canvas = Canvas::new(size, 168.0, dark(rng));
    let freq = |rng: &mut Rng| 1.0 + rng.below(4) as f64 + (rng.f64() - 0.5) * 0.02;
    let (fx, fy) = ([freq(rng), freq(rng)], [freq(rng), freq(rng)]);
    let (px, py) = (
        [rng.f64() * TAU, rng.f64() * TAU],
        [rng.f64() * TAU, rng.f64() * TAU],
    );
    let damping = 0.002 + rng.f64() * 0.004;
    let colour = light(rng);
    let point = |i: u32| {
        let t = i as f64 * 0.02;
        let e = (-damping * t).exp() * 168.0 * 0.22;
        (
            (84.0 + e * ((fx[0] * t + px[0]).sin() + (fx[1] * t + px[1]).sin())) as f32,
            (84.0 + e * ((fy[0] * t + py[0]).sin() + (fy[1] * t + py[1]).sin())) as f32,
        )
    };
    canvas.polyline((0..45_000).map(point), colour, 0.9, 0.85);
    canvas.pixmap
}
