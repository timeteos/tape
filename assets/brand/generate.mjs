// Draws the Tape app icon and writes every platform's files.
//
// The icon: a tape reel, seen from the front. The wound tape shows through the
// windows of the front flange; the loose end leaves the pack on the right and
// runs straight down, behind the flange, out of the frame.
//
// Run from the repo root after changing the drawing:
//   node assets/brand/generate.mjs
// The PNGs are rendered with headless Google Chrome: `google-chrome` on PATH,
// the installed app on macOS, or the binary named by $CHROME.

import { execFileSync } from "node:child_process";
import { mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";

const BG = { dark: "#1C1A18", light: "#F4EFE6" };
// Flange gradient, top left to bottom right ("Acier").
const INK = { dark: ["#C2CBDC", "#7887A3"], light: ["#5A6680", "#2E374A"] };

// The tape is the flange color halfway to the background: a second tone that
// stays opaque, so it reads the same on the tile and through the windows.
const mix = (a, b, t) => {
  const rgb = h => [1, 3, 5].map(i => parseInt(h.slice(i, i + 2), 16));
  const [x, y] = [rgb(a), rgb(b)];
  return "#" + x.map((v, i) => Math.round(v + (y[i] - v) * t).toString(16).padStart(2, "0")).join("");
};

// Geometry, on a 100×100 tile. The reel is always centered.
const C = 50, R = 30, PACK = 0.66 * R;
const WIN = { ri: 0.48 * R, ro: 0.74 * R, width: 44, round: 0.18 * R, at: [25, 145, 265] };
const HUB = 0.25 * R;
const TAPE = 6;

const pt = (r, deg) => {
  const a = deg * Math.PI / 180;
  return `${(C + r * Math.cos(a)).toFixed(2)} ${(C + r * Math.sin(a)).toFixed(2)}`;
};
const window_ = deg => {
  const [a0, a1] = [deg - WIN.width / 2, deg + WIN.width / 2];
  return `M${pt(WIN.ro, a0)} A${WIN.ro} ${WIN.ro} 0 0 1 ${pt(WIN.ro, a1)} `
    + `L${pt(WIN.ri, a1)} A${WIN.ri} ${WIN.ri} 0 0 0 ${pt(WIN.ri, a0)} Z`;
};
// Cassette hub: a round hole with six teeth pointing in.
const hub = () => {
  const w = HUB * 0.5, h = HUB * 0.38;
  const teeth = [0, 60, 120, 180, 240, 300].map(a =>
    `<rect x="${C - w / 2}" y="${C - HUB - 1}" width="${w}" height="${h + 1}" rx="${w * 0.2}" transform="rotate(${a} ${C} ${C})" fill="#fff"/>`);
  return `<circle cx="${C}" cy="${C}" r="${HUB}" fill="#000"/>${teeth.join("")}`;
};

// The reel, back to front: tape pack, loose end, front flange.
// `flange` and `tape` are fills; `end` is where the loose end stops (y), and
// `cap` rounds it when it stops in view instead of leaving the frame.
function reel({ flange, tape, tapeOpacity = 1, end, cap = "butt" }) {
  const x = C + PACK - TAPE / 2;
  const o = tapeOpacity === 1 ? "" : ` opacity="${tapeOpacity}"`;
  return `
  <g${o}>
    <circle cx="${C}" cy="${C}" r="${PACK}" fill="${tape}"/>
    <path d="M${x} ${C} V${end}" stroke="${tape}" stroke-width="${TAPE}" stroke-linecap="${cap}" fill="none"/>
  </g>
  <mask id="flange" maskUnits="userSpaceOnUse" x="-50" y="-50" width="200" height="200">
    <rect x="-50" y="-50" width="200" height="200" fill="#fff"/>
    <path d="${WIN.at.map(window_).join(" ")}" fill="#000" stroke="#000" stroke-width="${WIN.round}" stroke-linejoin="round"/>
    ${hub()}
  </mask>
  <circle cx="${C}" cy="${C}" r="${R}" fill="${flange}" mask="url(#flange)"/>`;
}

const gradients = ([a, b], bg) => `
  <linearGradient id="ink" gradientUnits="userSpaceOnUse" x1="14" y1="14" x2="86" y2="86">
    <stop offset="0" stop-color="${a}"/><stop offset="1" stop-color="${b}"/></linearGradient>
  <linearGradient id="tape" gradientUnits="userSpaceOnUse" x1="14" y1="14" x2="86" y2="86">
    <stop offset="0" stop-color="${mix(a, bg, 0.5)}"/><stop offset="1" stop-color="${mix(b, bg, 0.5)}"/></linearGradient>`;

const svg = (viewBox, body) =>
  `<svg xmlns="http://www.w3.org/2000/svg" viewBox="${viewBox}">${body}\n</svg>\n`;

// A theme's reel on its own (no background), the loose end stopping at `end`.
const themed = (theme, end, cap) => `
  <defs>${gradients(INK[theme], BG[theme])}</defs>
  ${reel({ flange: "url(#ink)", tape: "url(#tape)", end, cap })}`;

// Full-bleed square: iOS masks the corners itself.
const square = (theme, bg = BG[theme], ink = INK[theme]) => svg("0 0 100 100", `
  <defs>${gradients(ink, bg)}</defs>
  <rect width="100" height="100" fill="${bg}"/>
  ${reel({ flange: "url(#ink)", tape: "url(#tape)", end: 100 })}`);

// Rounded tile, for desktops and the web; `pad` leaves the margin icon themes expect.
const tile = (theme, pad) => svg(`${-pad} ${-pad} ${100 + 2 * pad} ${100 + 2 * pad}`, `
  <defs>${gradients(INK[theme], BG[theme])}
    <clipPath id="tile"><rect width="100" height="100" rx="22"/></clipPath></defs>
  <rect width="100" height="100" rx="22" fill="${BG[theme]}"/>
  <g clip-path="url(#tile)">${reel({ flange: "url(#ink)", tape: "url(#tape)", end: 100 })}</g>`);

// Android adaptive icon layers are 108dp, of which launchers show the middle
// 72dp: the 100-unit tile maps to those 72dp, so the canvas is 150 units.
// The loose end runs to the canvas edge; the launcher's mask cuts it.
const ADAPTIVE = "-25 -25 150 150";

const images = "apps/mobile/assets/images";
const FILES = [
  // Linux: installed as the hicolor scalable icon by apps/desktop/scripts/install-linux.sh and website/install.sh.
  { path: "assets/brand/tape.svg", svg: tile("light", 6) },
  // macOS: the tile on Apple's grid (824 of 1024 px); apps/desktop/scripts/bundle-macos.sh
  // makes the app's .icns from it.
  { path: "assets/brand/tape-macos.png", size: 1024, svg: tile("light", 12) },
  // iOS: light, dark and tinted (grayscale, the system tints it) appearances.
  { path: `${images}/icon.png`, size: 1024, svg: square("light") },
  { path: `${images}/icon-dark.png`, size: 1024, svg: square("dark") },
  { path: `${images}/icon-tinted.png`, size: 1024, svg: square("dark", "#000000", ["#FFFFFF", "#9A9A9A"]) },
  // Android: the foreground on app.json's background color, and the themed-icon
  // silhouette (launchers use its alpha only, so the tape is half transparent).
  { path: `${images}/android-icon-foreground.png`, size: 1024, svg: svg(ADAPTIVE, themed("light", 125)) },
  { path: `${images}/android-icon-monochrome.png`, size: 1024,
    svg: svg(ADAPTIVE, reel({ flange: "#fff", tape: "#fff", tapeOpacity: 0.5, end: 125 })) },
  // Splash screens: the reel alone, the loose end stopping in view.
  { path: `${images}/splash-icon.png`, size: 1024, svg: svg("0 0 100 100", themed("light", 92, "round")) },
  { path: `${images}/splash-icon-dark.png`, size: 1024, svg: svg("0 0 100 100", themed("dark", 92, "round")) },
  // Web: the Expo web build's favicon, and the project website's favicon and header logo.
  { path: `${images}/favicon.png`, size: 48, svg: tile("light", 0) },
  { path: "website/favicon.svg", svg: tile("light", 0) },
  ...windowsLogos(),
];

// Windows: the Store package's logos (apps/desktop/windows/AppxManifest.xml),
// named with the scale and target-size qualifiers that `makepri` indexes.
// The unplated target sizes are the taskbar, Start and File Explorer icons.
function windowsLogos() {
  const dir = "apps/desktop/windows/Assets";
  const logo = (name, base, scales, pad) => scales.map(scale => ({
    path: `${dir}/${name}.scale-${scale}.png`, size: base * scale / 100, svg: tile("light", pad),
  }));
  return [
    ...logo("Square44x44Logo", 44, [100, 200, 400], 2),
    ...[16, 24, 32, 48, 256].map(size => ({
      path: `${dir}/Square44x44Logo.targetsize-${size}_altform-unplated.png`, size, svg: tile("light", 2),
    })),
    ...logo("Square150x150Logo", 150, [100, 200], 20),
    ...logo("StoreLogo", 50, [100, 200], 2),
  ];
}

const chrome = process.env.CHROME
  || (process.platform === "darwin"
    ? "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome"
    : "google-chrome");
const work = mkdtempSync(join(tmpdir(), "tape-icon-"));
try {
  for (const file of FILES) {
    if (!file.size) {
      writeFileSync(file.path, file.svg);
      continue;
    }
    const page = join(work, "icon.html");
    const sized = file.svg.replace("<svg ", `<svg width="${file.size}" height="${file.size}" `);
    writeFileSync(page, `<!doctype html><style>html,body{margin:0}svg{display:block}</style>${sized}`);
    execFileSync(chrome, [
      "--headless=new", "--disable-gpu", "--hide-scrollbars",
      "--default-background-color=00000000",
      `--window-size=${file.size},${file.size}`,
      `--screenshot=${join(process.cwd(), file.path)}`,
      `file://${page}`,
    ], { stdio: "ignore" });
  }
} finally {
  rmSync(work, { recursive: true, force: true });
}
for (const file of FILES) console.log(file.path);
