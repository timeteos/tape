import { PixelRatio, useWindowDimensions } from "react-native";

import { RAIL_WIDTH } from "./Rail";

/** The screen's side margin the grid keeps. */
export const GRID_GUTTER = 16;
/** Between two covers, in a line and from one line to the next one's caption. */
export const GRID_GAP = 12;
export const GRID_COLUMNS = 2;
/** Between two lines of covers. */
export const GRID_ROW_GAP = 18;
/** Under a cover: the title's line (after 8) and the second line (after 2). */
export const TITLE_LINE = 18;
export const SUBTITLE_LINE = 16;
export const CAPTION_HEIGHT = 8 + TITLE_LINE + 2 + SUBTITLE_LINE;
/** The corner radius of a cover. */
export const COVER_RADIUS = 6;

/**
 * The width of a cover in the Library's album grid, which the tag sheet's
 * tiles have as well. It is on whole pixels, so that a line is as high as the
 * offsets computed for it say, however many there are.
 */
export function useCoverWidth() {
  return PixelRatio.roundToNearestPixel(
    (useWindowDimensions().width - GRID_GUTTER - RAIL_WIDTH - GRID_GAP) / GRID_COLUMNS,
  );
}
