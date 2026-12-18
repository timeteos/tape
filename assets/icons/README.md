# Shared icons

The canonical SVGs for desktop and mobile live here. Desktop declarations
are in `apps/desktop/src/icons.rs`; mobile renders the same files through
`SharedIcon.tsx` and its Metro SVG source transformer. `cargo test -p tape` checks the rules below.

- **Name**: `snake_case.svg`, the `Icon` variant in snake case
  (`Icon::ChevronDown` → `chevron_down.svg`). Name the drawing, not where it
  is used.
- **Grid**: 16×16, with this exact opening tag:
  `<svg width="16" height="16" viewBox="0 0 16 16" fill="none" xmlns="http://www.w3.org/2000/svg">`.
  Keep about 2px of margin around the drawing.
- **Style**: outlined, `stroke-width="1.2"`, drawn like IBM Plex, the UI font:
  flat ends and sharp corners (`stroke-linecap="butt"`,
  `stroke-linejoin="miter"`), tight curves, square dots. `home`, `person`,
  `settings`, `sliders` and the lines of `repeat*` keep round caps and joins.
  Small solid details (a dot, a light `opacity` fill) are fine. Playback
  controls (`player_*`) are filled with sharp corners, by convention.
- **Color**: draw in `black`. gpui uses the SVG as a mask and paints it with
  the theme color, so other colors and `currentColor` have no effect on desktop. Mobile
  replaces black with its theme tint when rendering.
- **Sources**: Zed's icon set first, then Lucide redrawn on the 16 grid
  (licenses in `LICENSES`).
- OS brand marks may be filled. Linux, Apple and Android come from Simple Icons 13.21.0.
- `broom` is filled too: IonutNeagu's public-domain broom from SVG Repo,
  scaled from its 50 grid, with its dust circles redrawn as one spark.
- A file not declared in `src/icons.rs` fails the tests. Delete icons the
  app no longer draws, and their variant.
