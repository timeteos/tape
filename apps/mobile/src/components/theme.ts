import { Platform, StyleSheet, useColorScheme } from "react-native";

/**
 * The app's colors, the desktop's (`apps/desktop/src/theme.rs`): a warm
 * light theme and a warm dark one, with one accent. The system's appearance
 * picks the theme, as the desktop's default "System" choice does.
 */
export type Palette = {
  /** The screens. */
  background: string;
  /** Sheets and menus, over the screens. */
  surface: string;
  /** Inputs, thumbnails without artwork, empty bars: a step from the background. */
  raised: string;
  /** A chosen segment, a pressed row. */
  active: string;
  line: string;
  /** A border that must show: a sheet's grab handle, a round button's rim. */
  lineStrong: string;
  text: string;
  secondary: string;
  muted: string;
  faint: string;
  accent: string;
  /** Text and icons on `accent`. */
  onAccent: string;
  /** A row the accent picks out: the search result a page opened on. */
  accentTint: string;
  /** Subtle warm accent wash on a surface (e.g. mini-player controlling another device). */
  accentSurface: string;
  error: string;
  /** Tint behind an error callout box. */
  errorTint: string;
  /** Border of an error callout box. */
  errorBorder: string;
  /** A problem that is not an error: a file gone missing, downloads paused. */
  warning: string;
  /** Under warning text: the desktop's `warning_bg`. */
  warningSurface: string;
  /** Something working: a device that answers. */
  success: string;
  /** Behind a sheet or a menu. */
  scrim: string;
  /** The status bar's and the navigation's own colors. */
  scheme: Scheme;
};

export type Scheme = "light" | "dark";

const dark: Palette = {
  background: "#15120E",
  surface: "#1D1915",
  raised: "#29241D",
  active: "#352E25",
  line: "#2A251E",
  lineStrong: "#3D352A",
  text: "#EDE8DD",
  secondary: "#C2B7A1",
  muted: "#B2A892",
  faint: "#8F8573",
  accent: "#A6583B",
  onAccent: "#FFF4F1",
  accentTint: "rgba(166, 88, 59, 0.22)",
  accentSurface: "#271E19",
  error: "#E67B6F",
  errorTint: "rgba(230, 123, 111, 0.14)",
  errorBorder: "rgba(230, 123, 111, 0.45)",
  warning: "#E8B35C",
  warningSurface: "rgba(232, 179, 92, 0.12)",
  success: "#8BBA92",
  scrim: "rgba(0, 0, 0, 0.6)",
  scheme: "dark",
};

const light: Palette = {
  background: "#F6F3EE",
  surface: "#FBF9F5",
  raised: "#E7E2D9",
  active: "#DDD6CA",
  line: "#E2DCD2",
  lineStrong: "#CFC6B8",
  text: "#231F1A",
  secondary: "#4F483E",
  muted: "#6F675B",
  faint: "#8A8174",
  accent: "#A6583B",
  onAccent: "#FFF4F1",
  accentTint: "rgba(166, 88, 59, 0.16)",
  accentSurface: "#F5EBE6",
  error: "#B23A2E",
  errorTint: "rgba(178, 58, 46, 0.08)",
  errorBorder: "rgba(178, 58, 46, 0.4)",
  warning: "#A86A0C",
  warningSurface: "rgba(217, 146, 28, 0.12)",
  success: "#3F7D4A",
  scrim: "rgba(26, 20, 16, 0.3)",
  scheme: "light",
};

/** What `StyleSheet.create` takes. */
type NamedStyles = Parameters<typeof StyleSheet.create>[0];

const palettes: Record<Scheme, Palette> = { light, dark };

/** The theme the system's appearance asks for; dark when it says nothing. */
export function useScheme(): Scheme {
  return useColorScheme() === "light" ? "light" : "dark";
}

/** The colors of the theme shown. */
export function useColors(): Palette {
  return palettes[useScheme()];
}

/** A hook giving the styles `build` makes from the theme's colors, made once per theme. */
export function makeStyles<T extends NamedStyles>(build: (colors: Palette) => T & NamedStyles): () => Readonly<T> {
  const built = {
    light: StyleSheet.create(build(light)),
    dark: StyleSheet.create(build(dark)),
  };
  return function useStyles() {
    return built[useScheme()];
  };
}

/**
 * The desktop's fonts, linked by the `expo-font` plugin (`app.json`): IBM
 * Plex Sans for the text, IBM Plex Mono for what a machine counts (times,
 * numbers). iOS knows a family by its name, Android by the plugin's.
 */
export const fonts = {
  sans: Platform.select({ ios: "IBM Plex Sans", default: "IBMPlexSans" }),
  mono: Platform.select({ ios: "IBM Plex Mono", default: "IBMPlexMono" }),
} as const;
