import { useCallback, useLayoutEffect, useMemo, useRef } from "react";

/** The rows of a listing the core has loaded: `rows` are those at `visibleStart..visibleEnd`. */
export type Window<T> = {
  totalCount: number;
  visibleStart: number;
  visibleEnd: number;
  rows: T[];
};

/** Stands for a row that is not loaded. */
export type PlaceholderItem = {
  id: string;
  placeholder: true;
  index: number;
};

export function isPlaceholder<T extends object>(
  item: T | PlaceholderItem,
): item is PlaceholderItem {
  return "placeholder" in item && item.placeholder === true;
}

/** Rows asked for beyond those on screen, on each side. */
const OVERSCAN = 200;

/** Every row of the listing: the loaded ones, and a placeholder for each other. */
export function useWindowedRows<T extends object>(
  listing: Window<T>,
): (T | PlaceholderItem)[] {
  return useMemo(() => {
    const items: (T | PlaceholderItem)[] = new Array(listing.totalCount);
    for (let i = 0; i < listing.totalCount; i++) {
      items[i] =
        i >= listing.visibleStart && i < listing.visibleEnd
          ? listing.rows[i - listing.visibleStart]
          : { id: `placeholder-${i}`, placeholder: true, index: i };
    }
    return items;
  }, [listing]);
}

/**
 * The callback for a list's `onViewableItemsChanged`: it tells `onRange` the
 * window of rows to load around those on screen. A grid's list reports the
 * index of each item, not of its line.
 */
export function useViewableRange(onRange: (start: number, end: number) => void) {
  // The list does not take a new viewability callback: it reads the latest.
  const latest = useRef(onRange);
  useLayoutEffect(() => {
    latest.current = onRange;
  });
  return useCallback(
    ({ viewableItems }: { viewableItems: { index?: number | null }[] }) => {
      const indices = viewableItems
        .map((v) => v.index)
        .filter((i): i is number => i != null);
      if (indices.length === 0) return;
      const first = Math.min(...indices);
      const last = Math.max(...indices);
      latest.current(Math.max(0, first - OVERSCAN), last + OVERSCAN);
    },
    [],
  );
}
