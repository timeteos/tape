//! Two or three heavily blurred discs of seeded colour on a seeded background:
//! out-of-focus artwork.

use crate::canvas::Canvas;
use crate::palette::hsl;
use crate::rng::Rng;
use tiny_skia::Pixmap;

pub fn draw(rng: &mut Rng, size: u32) -> Pixmap {
    let tone = |rng: &mut Rng, l: f32| hsl(rng.f() * 360.0, 12.0 + rng.f() * 16.0, l);
    let mut canvas = Canvas::new(size, 100.0, tone(rng, 22.0));
    for _ in 0..2 + rng.below(2) {
        let at = (rng.f() * 100.0, rng.f() * 100.0);
        let r = rng.range(25.0, 50.0);
        let l = rng.range(40.0, 65.0);
        canvas.glow(at, r, 14.0, tone(rng, l));
    }
    canvas.pixmap
}
