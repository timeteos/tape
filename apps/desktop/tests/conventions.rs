//! The rules of the desktop UI code that a compiler does not check. Each
//! test names the rule it enforces; `apps/desktop/README.md` explains them.

use std::fs;
use std::path::{Path, PathBuf};

/// Files that are larger than [`MAX_LINES`] today, with their size: they may
/// shrink, not grow. Split a surface rather than raise a number here.
const LARGE_FILES: &[(&str, usize)] = &[
    ("components/metadata_editor.rs", 1426),
    ("components/library_care.rs", 1109),
];
const MAX_LINES: usize = 900;

/// The non-test source files, as (path relative to `src/`, content).
fn sources() -> Vec<(String, String)> {
    fn walk(dir: &Path, root: &Path, out: &mut Vec<(String, String)>) {
        for entry in fs::read_dir(dir).unwrap() {
            let path: PathBuf = entry.unwrap().path();
            let name = path.file_name().unwrap().to_string_lossy();
            if path.is_dir() {
                if name != "tests" {
                    walk(&path, root, out);
                }
            } else if name.ends_with(".rs") && name != "tests.rs" {
                let relative = path.strip_prefix(root).unwrap().to_string_lossy();
                out.push((relative.into_owned(), fs::read_to_string(&path).unwrap()));
            }
        }
    }
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut out = Vec::new();
    walk(&root, &root, &mut out);
    assert!(out.len() > 20, "the sources were not found");
    out
}

/// The lines of `content` that contain `needle`, as `path:line: text`.
fn lines_with(path: &str, content: &str, needle: &str) -> Vec<String> {
    content
        .lines()
        .enumerate()
        .filter(|(_, line)| line.contains(needle))
        .map(|(n, line)| format!("{path}:{}: {}", n + 1, line.trim()))
        .collect()
}

fn assert_none(rule: &str, found: Vec<String>) {
    assert!(found.is_empty(), "{rule}:\n{}", found.join("\n"));
}

#[test]
fn colours_come_from_the_theme() {
    let found = sources()
        .iter()
        .filter(|(path, _)| path != "theme.rs")
        .flat_map(|(path, content)| {
            ["rgb(", "rgba(", "hsla("]
                .iter()
                .flat_map(|needle| lines_with(path, content, needle))
                .collect::<Vec<_>>()
        })
        .collect();
    assert_none(
        "a colour is a token of `theme.rs` (add one there), never a literal",
        found,
    );
}

#[test]
fn icons_are_drawn_by_ui_icon() {
    let found = sources()
        .iter()
        .filter(|(path, _)| path != "components/ui.rs")
        .flat_map(|(path, content)| lines_with(path, content, "svg()"))
        .collect();
    assert_none("draw an icon with `ui::icon`, not `svg()`", found);
}

#[test]
fn primitives_know_nothing_of_the_app() {
    let found = sources()
        .iter()
        .filter(|(path, _)| path == "components/ui.rs")
        .flat_map(|(path, content)| {
            ["TapeRoot", "tape_app", "AppCommand"]
                .iter()
                .flat_map(|needle| lines_with(path, content, needle))
                .collect::<Vec<_>>()
        })
        .collect();
    assert_none(
        "`ui.rs` holds presentational pieces only: state and commands stay in components",
        found,
    );
}

#[test]
fn no_silenced_lints() {
    let found = sources()
        .iter()
        .flat_map(|(path, content)| {
            ["allow(dead_code)", "allow(unused"]
                .iter()
                .flat_map(|needle| lines_with(path, content, needle))
                .collect::<Vec<_>>()
        })
        .collect();
    assert_none("delete unused code instead of silencing the lint", found);
}

#[test]
fn files_stay_small() {
    let sources = sources();
    let mut found = Vec::new();
    for (path, content) in &sources {
        let lines = content.lines().count();
        let max = LARGE_FILES
            .iter()
            .find(|(large, _)| large == path)
            .map_or(MAX_LINES, |(_, max)| *max);
        if lines > max {
            found.push(format!("{path}: {lines} lines, at most {max}"));
        }
    }
    for (large, _) in LARGE_FILES {
        assert!(
            sources.iter().any(|(path, _)| path == large),
            "{large} is gone: remove it from LARGE_FILES"
        );
    }
    assert_none(
        "split a file that grows too large by surface (see README)",
        found,
    );
}
