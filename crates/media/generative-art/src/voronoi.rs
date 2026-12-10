//! Voronoi: random points, each cell the area closest to one point, with dark
//! borders between cells. Stained glass, cracked mud.

use crate::canvas::from_fn;
use crate::palette::{dark, mix, palette};
use crate::rng::Rng;
use tiny_skia::Pixmap;

pub fn draw(rng: &mut Rng, size: u32) -> Pixmap {
    let n = 8 + rng.below(28);
    let side = size as f32;
    let points: Vec<(f32, f32)> = (0..n).map(|_| (rng.f() * side, rng.f() * side)).collect();
    let pal = palette(rng, 4);
    let colours: Vec<_> = points.iter().map(|_| rng.pick(&pal)).collect();
    let ink = dark(rng);
    let half_border = side * 0.0065;
    from_fn(size, |x, y| {
        let (x, y) = (x as f32 + 0.5, y as f32 + 0.5);
        let (mut d1, mut d2, mut first, mut second) = (f32::MAX, f32::MAX, 0, 0);
        for (i, p) in points.iter().enumerate() {
            let d = (p.0 - x).hypot(p.1 - y);
            if d < d1 {
                (d2, d1, second, first) = (d1, d, first, i);
            } else if d < d2 {
                (d2, second) = (d, i);
            }
        }
        // Distance to the border: the bisector of the two nearest points.
        let apart = (points[first].0 - points[second].0).hypot(points[first].1 - points[second].1);
        let to_border = (d2 * d2 - d1 * d1) / (2.0 * apart.max(1e-6));
        // One pixel of smoothing.
        let on_border = (half_border - to_border + 0.5).clamp(0.0, 1.0);
        mix(colours[first], ink, on_border)
    })
}
