use std::fs;

use image::{DynamicImage, ImageFormat};

use super::prepare;

#[test]
fn a_chosen_picture_is_decoded_bounded_and_hashed_before_it_is_placed() {
    let dir = tempfile::tempdir().unwrap();
    let scratch = dir.path().join("scratch");

    // JPEG magic, then nothing an image decoder accepts.
    let bad = dir.path().join("bad.jpg");
    fs::write(&bad, [0xff, 0xd8, 0xff, 0xe0, 0, 0, 0, 0]).unwrap();
    assert!(prepare(&bad, &scratch).is_err());
    assert!(fs::read_dir(&scratch).map_or(true, |mut entries| entries.next().is_none()));

    let path = dir.path().join("cover.png");
    DynamicImage::new_rgb8(2, 2)
        .save_with_format(&path, ImageFormat::Png)
        .unwrap();
    let prepared = prepare(&path, &scratch).unwrap();
    let original = fs::read(&path).unwrap();
    assert_eq!(prepared.extension, "png");
    assert_eq!(prepared.size, original.len() as u64);
    assert_eq!(fs::read(&prepared.path).unwrap(), original);
    assert_eq!(
        prepared.blob,
        tape_core::BlobId(*blake3::hash(&original).as_bytes())
    );

    let large = dir.path().join("oversize.png");
    fs::File::create(&large)
        .unwrap()
        .set_len(32 * 1024 * 1024 + 1)
        .unwrap();
    assert!(prepare(&large, &scratch).is_err());
}
