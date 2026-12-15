# Fonts

The desktop app's UI font: IBM Plex Sans 3.006, Regular, Medium, SemiBold and
Bold (the weights the UI uses), from IBM's repository (`IBM/plex`,
`packages/plex-sans/fonts/complete/ttf`). SIL Open Font License 1.1, in
`LICENSE.txt`.

The counters (times, years, numbers, counts) use IBM Plex Mono 2.005, Regular,
Medium and SemiBold, from the same repository
(`packages/plex-mono/fonts/complete/ttf`), same licence.

The app embeds them in its binary (`apps/desktop/src/assets.rs`) and names
the family on its root element, so the UI text does not depend on the fonts
installed on the system. Glyphs IBM Plex Sans lacks (Japanese, emoji) still
come from the system's fallback fonts. Without a font of its own, GPUI looks up
IBM Plex Sans on Linux, and on a system without it, it tries each fallback
family for every text run it shapes.

The mobile app links the same files into its native projects with the
`expo-font` config plugin (`apps/mobile/app.json`), and names the families in
`apps/mobile/src/components/theme.ts`.

The licence must ship with the fonts: any package of the desktop app
includes `LICENSE.txt` (the macOS bundle copies `assets/`).

The website (`website/fonts/`) serves WOFF2 subsets of Sans Regular, Sans
SemiBold and Mono Regular, cut to Latin-1 and punctuation, with the licence
beside them. After updating the fonts here, recreate them from the repo root:

    for f in IBMPlexSans-Regular IBMPlexSans-SemiBold IBMPlexMono-Regular; do
      uvx --from 'fonttools[woff]' pyftsubset assets/fonts/$f.ttf \
        --unicodes='U+0000-00FF,U+0131,U+0152-0153,U+02C6,U+02DA,U+02DC,U+2000-206F,U+2190-2193,U+2197,U+20AC,U+2122,U+2212' \
        --layout-features='kern,liga,calt' --flavor=woff2 --output-file=website/fonts/$f.woff2
    done
