//! Penrose rhombs, by subdividing Robinson triangles. Each picture shows its own
//! part of the never-repeating tiling.

use crate::canvas::{Canvas, Pt};
use crate::palette::{ink, palette};
use crate::rng::Rng;
use std::f32::consts::{PI, TAU};
use tiny_skia::Pixmap;

/// A triangle of one of the two kinds: its kind and corners.
type Tri = (usize, Pt, Pt, Pt);

fn lerp(p: Pt, q: Pt, t: f32) -> Pt {
    (p.0 + (q.0 - p.0) * t, p.1 + (q.1 - p.1) * t)
}

pub fn draw(rng: &mut Rng, size: u32) -> Pixmap {
    let phi = (1.0 + 5f32.sqrt()) / 2.0;
    let pal = palette(rng, 2);
    let corner = |k: f32| ((k * PI / 10.0).cos(), (k * PI / 10.0).sin());
    let mut tris: Vec<Tri> = (0..10)
        .map(|i| {
            let (mut b, mut c) = (corner(2.0 * i as f32 - 1.0), corner(2.0 * i as f32 + 1.0));
            if i % 2 == 0 {
                std::mem::swap(&mut b, &mut c);
            }
            (0, (0.0, 0.0), b, c)
        })
        .collect();
    for _ in 0..6 {
        let mut next = Vec::with_capacity(tris.len() * 3);
        for (kind, a, b, c) in tris {
            if kind == 0 {
                let p = lerp(a, b, 1.0 / phi);
                next.extend([(0, c, p, b), (1, p, c, a)]);
            } else {
                let q = lerp(b, a, 1.0 / phi);
                let r = lerp(b, c, 1.0 / phi);
                next.extend([(1, r, c, a), (1, q, r, b), (0, r, q, a)]);
            }
        }
        tris = next;
    }
    let zoom = rng.range(120.0, 260.0);
    let (sin, cos) = (rng.f() * TAU).sin_cos();
    let (cx, cy) = ((rng.f() - 0.5) * 0.6, (rng.f() - 0.5) * 0.6);
    let view = |(x, y): Pt| {
        let (x, y) = (x - cx, y - cy);
        (
            50.0 + zoom * (x * cos - y * sin),
            50.0 + zoom * (x * sin + y * cos),
        )
    };
    let mut canvas = Canvas::new(size, 100.0, ink());
    let mut outlines = Vec::new();
    for (kind, a, b, c) in tris {
        let (a, b, c) = (view(a), view(b), view(c));
        let pts = [a, b, c];
        if pts.iter().all(|p| p.0 < -10.0)
            || pts.iter().all(|p| p.0 > 110.0)
            || pts.iter().all(|p| p.1 < -10.0)
            || pts.iter().all(|p| p.1 > 110.0)
        {
            continue;
        }
        // The fill's own colour as edge hides the seams between triangles.
        canvas.polygon(&pts, pal[kind], Some((pal[kind], 0.6)));
        outlines.push([c, a, b]);
    }
    for line in outlines {
        canvas.polyline(line, ink(), 1.2, 1.0);
    }
    canvas.pixmap
}
