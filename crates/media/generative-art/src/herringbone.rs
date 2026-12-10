//! Herringbone: a periodic cell of two bricks, seen at a random rotation,
//! scale and offset. Colour per kind of brick, or at random.

use crate::canvas::{Canvas, Pt};
use crate::palette::{ink, palette};
use crate::rng::Rng;
use tiny_skia::Pixmap;

pub fn draw(rng: &mut Rng, size: u32) -> Pixmap {
    let (theta, scale) = (rng.f() * std::f32::consts::TAU, rng.range(6.0, 12.0));
    let (ox, oy) = (rng.f() * 50.0, rng.f() * 50.0);
    let (sin, cos) = theta.sin_cos();
    let view = |(x, y): Pt| {
        let (x, y) = (x * scale + ox, y * scale + oy);
        (50.0 + x * cos - y * sin, 50.0 + x * sin + y * cos)
    };
    let colours = 3 + rng.below(2);
    let pal = palette(rng, colours);
    let by_kind = rng.chance(0.55);
    let mut canvas = Canvas::new(size, 100.0, pal[0]);
    // One cell: a flat brick and an upright one; lattice vectors (1, 1) and (2, -2).
    let bricks = [
        [(0.0, 0.0), (2.0, 0.0), (2.0, 1.0), (0.0, 1.0)],
        [(0.0, 1.0), (1.0, 1.0), (1.0, 3.0), (0.0, 3.0)],
    ];
    for i in -22..=22 {
        for j in -22..=22 {
            let (dx, dy) = ((i + 2 * j) as f32, (i - 2 * j) as f32);
            for (kind, brick) in bricks.iter().enumerate() {
                let q = brick.map(|(x, y)| view((x + dx, y + dy)));
                if q.iter().all(|p| p.0 < -5.0)
                    || q.iter().all(|p| p.0 > 105.0)
                    || q.iter().all(|p| p.1 < -5.0)
                    || q.iter().all(|p| p.1 > 105.0)
                {
                    continue;
                }
                let fill = if by_kind {
                    pal[kind % pal.len()]
                } else {
                    pal[rng.below(pal.len())]
                };
                canvas.polygon(&q, fill, Some((ink(), 1.4)));
            }
        }
    }
    canvas.pixmap
}
