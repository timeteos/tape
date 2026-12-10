//! Bauhaus grid: 2×2 to 5×5 cells, each one flat shape. Shapes may spill over
//! the neighbouring cells, which the cells drawn after them cover.

use crate::canvas::Canvas;
use crate::palette::{dark, palette};
use crate::rng::Rng;
use tiny_skia::{Pixmap, Rect};

const SIDE: f32 = 168.0;

pub fn draw(rng: &mut Rng, size: u32) -> Pixmap {
    let n = rng.pick(&[2, 3, 3, 4, 5]);
    let c = SIDE / n as f32;
    let pal = palette(rng, 4);
    let mut canvas = Canvas::new(size, SIDE, pal[0]);
    for i in 0..n {
        for j in 0..n {
            let (x, y) = (i as f32 * c, j as f32 * c);
            let bg = rng.pick(&pal);
            let mut fg = rng.pick(&pal);
            if fg == bg {
                fg = dark(rng);
            }
            canvas.rect(x, y, c + 0.5, c + 0.5, bg);
            let corner = rng.below(4);
            let (cx, cy) = (x + (corner & 1) as f32 * c, y + (corner >> 1) as f32 * c);
            match rng.below(7) {
                // A disc centred on a corner: a quarter shows in this cell.
                0 => canvas.disc((cx, cy), c, fg),
                1 => canvas.disc(
                    (x + c / 2.0, y + c / 2.0),
                    c / 2.0 * rng.range(0.5, 1.0),
                    fg,
                ),
                2 => {
                    let mut pts = vec![(x, y), (x + c, y), (x + c, y + c), (x, y + c)];
                    pts.remove(corner);
                    canvas.fill(fg, |b| {
                        b.move_to(pts[0].0, pts[0].1);
                        b.line_to(pts[1].0, pts[1].1);
                        b.line_to(pts[2].0, pts[2].1);
                        b.close();
                    });
                }
                // A disc centred on the middle of an edge: a half shows.
                3 => {
                    let at = if rng.chance(0.5) {
                        (x + c / 2.0, cy)
                    } else {
                        (cx, y + c / 2.0)
                    };
                    canvas.disc(at, c / 2.0, fg);
                }
                4 => {
                    let stripes = rng.pick(&[3.0, 4.0, 5.0]);
                    canvas.fill(fg, |b| {
                        for t in 0..stripes as u32 {
                            let top = y + t as f32 * c / stripes;
                            if let Some(r) = Rect::from_xywh(x, top, c, c / stripes / 2.0) {
                                b.push_rect(r);
                            }
                        }
                    });
                }
                5 => canvas.rect(x + c / 4.0, y + c / 4.0, c / 2.0, c / 2.0, fg),
                _ => {}
            }
        }
    }
    canvas.pixmap
}
