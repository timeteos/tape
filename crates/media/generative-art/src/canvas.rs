//! A square pixmap drawn in a fixed coordinate space (`extent` units wide),
//! scaled to the pixel size.

use crate::palette::Rgb;
use tiny_skia::{
    Color, FillRule, GradientStop, LineCap, LineJoin, Paint, PathBuilder, Pixmap, Point,
    PremultipliedColorU8, RadialGradient, Rect, SpreadMode, Stroke, Transform,
};

pub type Pt = (f32, f32);

pub struct Canvas {
    pub pixmap: Pixmap,
    transform: Transform,
}

fn byte(v: f32) -> u8 {
    v.round().clamp(0.0, 255.0) as u8
}

fn color(c: Rgb, alpha: f32) -> Color {
    Color::from_rgba8(byte(c[0]), byte(c[1]), byte(c[2]), byte(alpha * 255.0))
}

fn paint(c: Rgb, alpha: f32) -> Paint<'static> {
    let mut p = Paint::default();
    p.set_color(color(c, alpha));
    p
}

impl Canvas {
    pub fn new(size: u32, extent: f32, background: Rgb) -> Self {
        let mut pixmap = Pixmap::new(size, size).expect("size is not zero");
        pixmap.fill(color(background, 1.0));
        let k = size as f32 / extent;
        Self {
            pixmap,
            transform: Transform::from_scale(k, k),
        }
    }

    pub fn rect(&mut self, x: f32, y: f32, w: f32, h: f32, c: Rgb) {
        if let Some(r) = Rect::from_xywh(x, y, w, h) {
            self.pixmap
                .fill_rect(r, &paint(c, 1.0), self.transform, None);
        }
    }

    pub fn polygon(&mut self, points: &[Pt], fill: Rgb, edge: Option<(Rgb, f32)>) {
        let mut b = PathBuilder::new();
        for (i, &(x, y)) in points.iter().enumerate() {
            if i == 0 {
                b.move_to(x, y);
            } else {
                b.line_to(x, y);
            }
        }
        b.close();
        let Some(path) = b.finish() else { return };
        self.pixmap.fill_path(
            &path,
            &paint(fill, 1.0),
            FillRule::Winding,
            self.transform,
            None,
        );
        if let Some((c, width)) = edge {
            self.stroke(&path, c, width, 1.0);
        }
    }

    pub fn polyline(&mut self, points: impl IntoIterator<Item = Pt>, c: Rgb, width: f32, a: f32) {
        let mut b = PathBuilder::new();
        for (i, (x, y)) in points.into_iter().enumerate() {
            if i == 0 {
                b.move_to(x, y);
            } else {
                b.line_to(x, y);
            }
        }
        if let Some(path) = b.finish() {
            self.stroke(&path, c, width, a);
        }
    }

    fn stroke(&mut self, path: &tiny_skia::Path, c: Rgb, width: f32, alpha: f32) {
        let stroke = Stroke {
            width,
            line_cap: LineCap::Round,
            line_join: LineJoin::Round,
            ..Stroke::default()
        };
        self.pixmap
            .stroke_path(path, &paint(c, alpha), &stroke, self.transform, None);
    }

    /// A disc of radius `r` with a soft edge `blur` wide, over the whole square.
    pub fn glow(&mut self, (x, y): Pt, r: f32, blur: f32, c: Rgb) {
        let outer = r + 2.0 * blur;
        let stops = [
            (0.0, 1.0),
            ((r - blur) / outer, 0.97),
            (r / outer, 0.5),
            ((r + blur) / outer, 0.1),
            (1.0, 0.0),
        ]
        .map(|(at, a)| GradientStop::new(at, color(c, a)));
        let centre = Point::from_xy(x, y);
        let Some(shader) = RadialGradient::new(
            centre,
            0.0,
            centre,
            outer,
            stops.to_vec(),
            SpreadMode::Pad,
            self.transform,
        ) else {
            return;
        };
        let p = Paint {
            shader,
            ..Paint::default()
        };
        let (w, h) = (self.pixmap.width() as f32, self.pixmap.height() as f32);
        let mut b = PathBuilder::new();
        if let Some(rect) = Rect::from_xywh(0.0, 0.0, w, h) {
            b.push_rect(rect);
        }
        if let Some(path) = b.finish() {
            self.pixmap
                .fill_path(&path, &p, FillRule::Winding, Transform::identity(), None);
        }
    }

    /// A disc with a hard edge.
    pub fn disc(&mut self, (x, y): Pt, r: f32, c: Rgb) {
        if let Some(path) = PathBuilder::from_circle(x, y, r) {
            self.pixmap.fill_path(
                &path,
                &paint(c, 1.0),
                FillRule::Winding,
                self.transform,
                None,
            );
        }
    }

    /// Fills `path` made of rectangles and other shapes built by `f`.
    pub fn fill(&mut self, c: Rgb, f: impl FnOnce(&mut PathBuilder)) {
        let mut b = PathBuilder::new();
        f(&mut b);
        if let Some(path) = b.finish() {
            self.pixmap.fill_path(
                &path,
                &paint(c, 1.0),
                FillRule::Winding,
                self.transform,
                None,
            );
        }
    }
}

/// A picture made pixel by pixel: `f(x, y)` is the colour of pixel (x, y).
pub fn from_fn(size: u32, mut f: impl FnMut(u32, u32) -> Rgb) -> Pixmap {
    let mut pixmap = Pixmap::new(size, size).expect("size is not zero");
    for (i, px) in pixmap.pixels_mut().iter_mut().enumerate() {
        let c = f(i as u32 % size, i as u32 / size);
        *px = PremultipliedColorU8::from_rgba(byte(c[0]), byte(c[1]), byte(c[2]), 255)
            .expect("opaque");
    }
    pixmap
}

/// How many points a density picture plays: `per_168` at 168 px, and as many
/// per pixel at any other size, so the look does not change with the size.
pub fn point_count(size: u32, per_168: usize) -> usize {
    let k = size as f64 / 168.0;
    ((per_168 as f64 * k * k) as usize).max(1000)
}
