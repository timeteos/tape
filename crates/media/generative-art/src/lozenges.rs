//! A random lozenge tiling: a pile of cubes in a corner, seen from above. The
//! floor and the two walls make a hexagon that covers the whole square.

use crate::canvas::{Canvas, Pt};
use crate::palette::{ink, palette};
use crate::rng::Rng;
use tiny_skia::Pixmap;

const N: usize = 10;

#[allow(clippy::needless_range_loop)] // `h[i - 1][j]` and `h[i][j - 1]` need the indices
pub fn draw(rng: &mut Rng, size: u32) -> Pixmap {
    let pal = palette(rng, 3);
    let s = rng.range(10.0, 14.0);
    let (shift_x, shift_y) = ((rng.f() - 0.5) * 16.0, (rng.f() - 0.5) * 16.0);
    // Column heights, never higher than the neighbours towards the corner.
    let mut h = [[0usize; N]; N];
    for i in 0..N {
        for j in 0..N {
            let up = (if i > 0 { h[i - 1][j] } else { N }).min(if j > 0 { h[i][j - 1] } else { N });
            h[i][j] = up.saturating_sub((rng.f() * 2.4) as usize);
        }
    }
    let project = |x: f32, y: f32, z: f32| -> Pt {
        (
            50.0 + shift_x + (x - y) * 3f32.sqrt() / 2.0 * s,
            52.0 + shift_y + ((x + y) / 2.0 - z) * s,
        )
    };
    // Faces as (depth, corners, colour), painted back to front.
    let mut faces: Vec<(f32, [Pt; 4], usize)> = Vec::new();
    for i in 0..N {
        for j in 0..N {
            let (x, y) = (i as f32, j as f32);
            let floor = [
                (x, y, 0.0),
                (x + 1.0, y, 0.0),
                (x + 1.0, y + 1.0, 0.0),
                (x, y + 1.0, 0.0),
            ];
            faces.push(((i + j) as f32, floor.map(|(a, b, c)| project(a, b, c)), 0));
            for k in 0..h[i][j] {
                let (z, d) = (k as f32, (i + j + k) as f32 + 1.5);
                let top = [
                    (x, y, z + 1.0),
                    (x + 1.0, y, z + 1.0),
                    (x + 1.0, y + 1.0, z + 1.0),
                    (x, y + 1.0, z + 1.0),
                ];
                let right = [
                    (x + 1.0, y, z),
                    (x + 1.0, y + 1.0, z),
                    (x + 1.0, y + 1.0, z + 1.0),
                    (x + 1.0, y, z + 1.0),
                ];
                let left = [
                    (x, y + 1.0, z),
                    (x + 1.0, y + 1.0, z),
                    (x + 1.0, y + 1.0, z + 1.0),
                    (x, y + 1.0, z + 1.0),
                ];
                for (face, class) in [(top, 0), (right, 1), (left, 2)] {
                    faces.push((d, face.map(|(a, b, c)| project(a, b, c)), class));
                }
            }
        }
    }
    for k in 0..N {
        for t in 0..N {
            let (k, t) = (k as f32, t as f32);
            let a = [
                (0.0, t, k),
                (0.0, t + 1.0, k),
                (0.0, t + 1.0, k + 1.0),
                (0.0, t, k + 1.0),
            ];
            let b = [
                (t, 0.0, k),
                (t + 1.0, 0.0, k),
                (t + 1.0, 0.0, k + 1.0),
                (t, 0.0, k + 1.0),
            ];
            faces.push((-1.0, a.map(|(x, y, z)| project(x, y, z)), 1));
            faces.push((-1.0, b.map(|(x, y, z)| project(x, y, z)), 2));
        }
    }
    faces.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut canvas = Canvas::new(size, 100.0, ink());
    for (_, corners, class) in faces {
        canvas.polygon(&corners, pal[class], Some((ink(), 1.1)));
    }
    canvas.pixmap
}
