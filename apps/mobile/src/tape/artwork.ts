import { PixelRatio } from "react-native";

import type { ArtworkDto } from "./types";

/** Whether two covers have the same files. */
export function sameArtwork(a: ArtworkDto | null, b: ArtworkDto | null): boolean {
  if (a == null || b == null) return a === b;
  return (
    a.original === b.original &&
    a.thumbnails.length === b.thumbnails.length &&
    a.thumbnails.every(([, path], i) => path === b.thumbnails[i][1])
  );
}

/**
 * The file to draw a cover `sizeDp` wide: the smallest thumbnail at least that
 * many pixels wide, else the original, else the largest thumbnail (as
 * `Artwork::path` in Rust).
 */
export function artworkUri(artwork: ArtworkDto | null | undefined, sizeDp: number): string | null {
  if (artwork == null) return null;
  const edge = PixelRatio.getPixelSizeForLayoutSize(sizeDp);
  const { thumbnails } = artwork;
  const path =
    thumbnails.find(([thumbnailEdge]) => thumbnailEdge >= edge)?.[1] ??
    artwork.original ??
    thumbnails[thumbnails.length - 1]?.[1];
  return path == null ? null : `file://${path}`;
}
