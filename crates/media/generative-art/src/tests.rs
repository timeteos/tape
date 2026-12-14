use crate::{Family, generate_image};
use std::collections::HashSet;

#[test]
fn same_inputs_same_pixels() {
    for family in Family::ALL {
        assert_eq!(
            generate_image(family, 7, 64),
            generate_image(family, 7, 64),
            "{family:?}"
        );
    }
}

#[test]
fn different_seeds_different_pixels() {
    for family in Family::ALL {
        assert_ne!(
            generate_image(family, 1, 64),
            generate_image(family, 2, 64),
            "{family:?}"
        );
    }
}

#[test]
fn every_size_works() {
    for family in Family::ALL {
        for size in [1, 16, 84] {
            let image = generate_image(family, 3, size);
            assert_eq!(image.dimensions(), (size, size), "{family:?}");
        }
    }
}

#[test]
fn no_picture_is_flat() {
    for family in Family::ALL {
        for seed in 0..32 {
            let image = generate_image(family, seed, 84);
            let colours: HashSet<_> = image.pixels().collect();
            assert!(colours.len() > 3, "{family:?} seed {seed} is flat");
            assert!(image.pixels().all(|p| p.0[3] == 255), "{family:?}");
        }
    }
}
