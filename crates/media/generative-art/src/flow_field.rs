//! Flow field: hundreds of short lines following a smooth random direction
//! field, like iron filings or wind maps.

use crate::canvas::Canvas;
use crate::palette::{dark, lights};
use crate::rng::Rng;
use tiny_skia::Pixmap;

pub fn draw(rng: &mut Rng, size: u32) -> Pixmap {
    let mut canvas = Canvas::new(size, 168.0, dark(rng));
    let waves: Vec<[f32; 3]> = (0..4)
        .map(|_| {
            [
                (rng.f() - 0.5) * 0.08,
                (rng.f() - 0.5) * 0.08,
                rng.f() * 6.0,
            ]
        })
        .collect();
    let angle = |x: f32, y: f32| {
        waves
            .iter()
            .map(|[a, b, p]| (a * x + b * y + p).sin() * 2.0)
            .sum::<f32>()
    };
    let pal = lights(rng, 2);
    for i in 0..260 {
        let (mut x, mut y) = (rng.f() * 168.0, rng.f() * 168.0);
        let mut line = vec![(x, y)];
        for _ in 0..40 {
            let a = angle(x, y);
            x += a.cos() * 1.5;
            y += a.sin() * 1.5;
            line.push((x, y));
        }
        canvas.polyline(line, pal[i % 2], 1.1, 0.7);
    }
    canvas.pixmap
}
