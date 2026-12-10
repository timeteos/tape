//! Rectangle subdivision: split the square at random, again and again.

use crate::canvas::Canvas;
use crate::palette::{ink, palette};
use crate::rng::Rng;
use tiny_skia::Pixmap;

type Rect = (f32, f32, f32, f32);

fn split(rng: &mut Rng, out: &mut Vec<Rect>, (x, y, w, h): Rect, depth: u32) {
    if depth > 4 || (depth > 1 && rng.chance(0.25)) || w < 14.0 || h < 14.0 {
        out.push((x, y, w, h));
    } else if if w > h {
        rng.chance(0.8)
    } else {
        rng.chance(0.2)
    } {
        let c = w * rng.range(0.3, 0.7);
        split(rng, out, (x, y, c, h), depth + 1);
        split(rng, out, (x + c, y, w - c, h), depth + 1);
    } else {
        let c = h * rng.range(0.3, 0.7);
        split(rng, out, (x, y, w, c), depth + 1);
        split(rng, out, (x, y + c, w, h - c), depth + 1);
    }
}

pub fn draw(rng: &mut Rng, size: u32) -> Pixmap {
    let pal = palette(rng, 4);
    let mut rects = Vec::new();
    split(rng, &mut rects, (0.0, 0.0, 100.0, 100.0), 0);
    let mut canvas = Canvas::new(size, 100.0, ink());
    for (x, y, w, h) in rects {
        let corners = [(x, y), (x + w, y), (x + w, y + h), (x, y + h)];
        canvas.polygon(&corners, pal[rng.below(pal.len())], Some((ink(), 2.0)));
    }
    canvas.pixmap
}
