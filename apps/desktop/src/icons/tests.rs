use super::Icon;
use std::path::Path;

const HEADER: &str = r#"<svg width="16" height="16" viewBox="0 0 16 16" fill="none" xmlns="http://www.w3.org/2000/svg">"#;

fn snake_case(name: &str) -> String {
    let mut out = String::new();
    for (i, c) in name.chars().enumerate() {
        if c.is_uppercase() && i > 0 {
            out.push('_');
        }
        out.push(c.to_ascii_lowercase());
    }
    out
}

/// The icon set follows one style guide (assets/icons/README.md).
#[test]
fn icons_follow_the_style_guide() {
    let assets = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets");
    for icon in Icon::ALL {
        let path = icon.asset_path();
        assert_eq!(
            path,
            format!("icons/{}.svg", snake_case(&format!("{icon:?}"))),
            "{icon:?}: the file is named after the variant"
        );
        let svg = std::fs::read_to_string(assets.join(path))
            .unwrap_or_else(|error| panic!("{path}: {error}"));
        assert!(svg.starts_with(HEADER), "{path}: 16x16 grid header");
        for stroke_width in svg.split("stroke-width=\"").skip(1) {
            let width = stroke_width.split('"').next().unwrap();
            assert!(
                width == "1.2" || (path.contains("player_") && width == "0.8"),
                "{path}: stroke width {width}, expected 1.2"
            );
        }
        for element in svg.split('<').filter(|e| e.contains(" stroke=\"black\"")) {
            let round = element.contains(r#"stroke-linecap="round""#)
                && element.contains(r#"stroke-linejoin="round""#);
            let flat = element.contains(r#"stroke-linecap="butt""#)
                && element.contains(r#"stroke-linejoin="miter""#);
            assert!(
                round || flat,
                "{path}: round caps and joins, or flat caps and sharp joins"
            );
        }
        assert!(
            !svg.contains('#') && !svg.contains("currentColor"),
            "{path}: draw in black, the theme colors the icon"
        );
    }
}

/// Every shared icon is declared on desktop or referenced by mobile.
#[test]
fn no_unused_icon_files() {
    let mobile = include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../mobile/src/components/SharedIcon.tsx"
    ));
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/icons");
    for entry in std::fs::read_dir(dir).unwrap() {
        let name = entry.unwrap().file_name().into_string().unwrap();
        if name.ends_with(".svg") {
            assert!(
                Icon::ALL
                    .iter()
                    .any(|icon| icon.asset_path() == format!("icons/{name}"))
                    || mobile.contains(&format!("assets/icons/{name}\"")),
                "{name} is not used by desktop or mobile"
            );
        }
    }
}
