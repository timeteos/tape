use super::*;

#[test]
fn system_follows_appearance_and_explicit_choices_override_it() {
    for (appearance, light) in [
        (WindowAppearance::Light, true),
        (WindowAppearance::VibrantLight, true),
        (WindowAppearance::Dark, false),
        (WindowAppearance::VibrantDark, false),
    ] {
        assert_eq!(is_light(ThemeChoice::System, appearance), light);
        assert!(is_light(ThemeChoice::Light, appearance));
        assert!(!is_light(ThemeChoice::Dark, appearance));
    }
}

#[test]
fn track_row_height_scales_both_densities_with_text_size() {
    for (size, comfortable, compact) in [
        (TextSize::Small, 32.4, 25.2),
        (TextSize::Default, 36., 28.),
        (TextSize::Large, 41.4, 32.2),
    ] {
        let height = |density| track_row_height(density, size).as_f32();
        assert!((height(RowDensity::Comfortable) - comfortable).abs() < 0.001);
        assert!((height(RowDensity::Compact) - compact).abs() < 0.001);
    }
}
