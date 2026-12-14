//! A contact sheet of every family: one row each, 12 seeds per row.
//! Usage: `gallery out.png`.

use image::{Rgba, RgbaImage, imageops};
use tape_generative_art::{Family, generate_image};

const TILE: u32 = 96;
const GAP: u32 = 4;
const SEEDS: u32 = 12;

fn main() {
    let path = std::env::args().nth(1).expect("usage: gallery <out.png>");
    let width = GAP + SEEDS * (TILE + GAP);
    let height = GAP + Family::ALL.len() as u32 * (TILE + GAP);
    let mut sheet = RgbaImage::from_pixel(width, height, Rgba([21, 18, 14, 255]));
    for (row, family) in Family::ALL.into_iter().enumerate() {
        for seed in 0..SEEDS {
            let tile = generate_image(family, seed as u64, TILE);
            let x = GAP + seed * (TILE + GAP);
            let y = GAP + row as u32 * (TILE + GAP);
            imageops::replace(&mut sheet, &tile, x as i64, y as i64);
        }
    }
    sheet.save(&path).expect("write the PNG");
}
