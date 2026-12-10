//! Generated square pictures: the picture a tag gets when it is created.
//!
//! One module per [`Family`]. Each draws from a [`Rng`](rng::Rng) in a fixed
//! coordinate space scaled to the pixel size, so the same `(family, seed, size)`
//! gives the same pixels in one build, and a picture looks the same at any size.
//! Other platforms may round differently: the picture is stored once and synced
//! as a file, never redrawn.

mod attractor;
mod bauhaus;
mod canvas;
mod flame;
mod flow_field;
mod harmonograph;
mod herringbone;
mod lozenges;
mod palette;
mod penrose;
mod rectangles;
mod rng;
mod soft_gradient;
mod voronoi;

#[cfg(test)]
mod tests;

/// The kinds of picture.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Family {
    SoftGradient,
    Herringbone,
    PenroseRhombs,
    Lozenges,
    RectangleSubdivision,
    Harmonograph,
    StrangeAttractor,
    Voronoi,
    FlowField,
    FractalFlame,
    BauhausGrid,
}

impl Family {
    pub const ALL: [Family; 11] = [
        Family::SoftGradient,
        Family::Herringbone,
        Family::PenroseRhombs,
        Family::Lozenges,
        Family::RectangleSubdivision,
        Family::Harmonograph,
        Family::StrangeAttractor,
        Family::Voronoi,
        Family::FlowField,
        Family::FractalFlame,
        Family::BauhausGrid,
    ];
}

/// The largest side drawn: a bigger `size` is drawn at this one.
pub const MAX_SIZE: u32 = 4096;

/// A `size`×`size` picture of `family`, the same for the same `seed`.
pub fn generate_image(family: Family, seed: u64, size: u32) -> image::RgbaImage {
    let size = size.clamp(1, MAX_SIZE);
    let rng = &mut rng::Rng::new(seed);
    let pixmap = match family {
        Family::SoftGradient => soft_gradient::draw(rng, size),
        Family::Herringbone => herringbone::draw(rng, size),
        Family::PenroseRhombs => penrose::draw(rng, size),
        Family::Lozenges => lozenges::draw(rng, size),
        Family::RectangleSubdivision => rectangles::draw(rng, size),
        Family::Harmonograph => harmonograph::draw(rng, size),
        Family::StrangeAttractor => attractor::draw(rng, size),
        Family::Voronoi => voronoi::draw(rng, size),
        Family::FlowField => flow_field::draw(rng, size),
        Family::FractalFlame => flame::draw(rng, size),
        Family::BauhausGrid => bauhaus::draw(rng, size),
    };
    // Every picture starts with an opaque fill, so the bytes are not premultiplied.
    image::RgbaImage::from_raw(size, size, pixmap.take()).expect("size × size × 4 bytes")
}
