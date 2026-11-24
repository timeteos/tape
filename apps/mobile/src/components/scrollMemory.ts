import { useCallback, useEffect, useRef, useState, type RefObject } from "react";
import type {
  LayoutChangeEvent,
  NativeScrollEvent,
  NativeSyntheticEvent,
} from "react-native";
import type { SharedValue } from "react-native-reanimated";
import { TAB_BAR_HEIGHT, useOffsetScrollHandler } from "./CollapsingCatalog";

/**
 * Where each listing of the Library was scrolled to, in this session: one
 * offset for each (tag selection, listing, sort). The core keeps the same for
 * the rows it loads (ADR 0012, "The window"); this is the phone's side.
 */
export class ScrollMemory {
  private offsets = new Map<string, number>();

  /** Where `key` was left: the top for a listing not seen yet. */
  get(key: string): number {
    return this.offsets.get(key) ?? 0;
  }

  set(key: string, offset: number) {
    this.offsets.set(key, offset);
  }
}

type Scrollable = {
  scrollToOffset(params: { offset: number; animated?: boolean }): void;
};

/**
 * The scroll of one of the Library's lists, of rows of one height (`rowHeight`,
 * `columns` to a line) from `contentTop`, with `bottom` after the last one:
 * - `scrollProps`, for the list: its offset in `scrollY` (which the top of the
 *   Library follows), and where it was left kept in `memory`;
 * - `onLayout`, for the view the list fills: its height is what the list shows;
 * - `railProps`, for its `Rail`.
 *
 * `scrollKey` names the listing the list shows: when it changes (another tag
 * selection, another sort) the list goes to the offset kept for the new one,
 * the top if there is none, never past the end of its content. `topInset`
 * changes when the top of the Library does (it is measured, and depends on the
 * selection): the offsets kept count it, so a list the user has not scrolled
 * since it came up is put back at its offset under the new inset.
 */
export function useCatalogListScroll({
  list,
  scrollKey,
  memory,
  scrollY,
  topInset,
  contentTop,
  rowHeight,
  columns,
  bottom,
  total,
  onScrub,
}: {
  list: RefObject<Scrollable | null>;
  scrollKey: string;
  memory: ScrollMemory;
  scrollY: SharedValue<number>;
  /** What the top of the Library covers. */
  topInset: number;
  /** Where the first row is in the list's content. */
  contentTop: number;
  rowHeight: number;
  columns: number;
  bottom: number;
  total: number;
  /** Told when the rail is being dragged. */
  onScrub: (scrubbing: boolean) => void;
}) {
  const [viewport, setViewport] = useState(0);
  const contentHeight = contentTop + Math.ceil(total / columns) * rowHeight + bottom;
  // Not known before the list is laid out.
  const maxOffset = viewport > 0 ? Math.max(0, contentHeight - viewport) : null;

  // The listing whose offset was last put back, and whether that is done: it
  // waits for the list's height when that was not known yet.
  const restored = useRef<string | null>(null);
  const pending = useRef(false);
  // The listing a scroll started on: the end of a fling that began on another one is not kept.
  const scrolling = useRef<string | null>(null);
  // The inset the offset was last put back under, and whether the user has scrolled since.
  const restoredInset = useRef(topInset);
  const touched = useRef(false);
  useEffect(() => {
    if (restored.current !== scrollKey) {
      // A list that comes up is at the top, whatever the offset the Library kept for it.
      if (restored.current === null) scrollY.set(0);
      restored.current = scrollKey;
      pending.current = true;
      scrolling.current = null;
      touched.current = false;
    } else if (restoredInset.current !== topInset && !touched.current) {
      pending.current = true;
    }
    restoredInset.current = topInset;
    if (!pending.current) return;
    const saved = memory.get(scrollKey);
    list.current?.scrollToOffset({
      offset: maxOffset == null ? saved : Math.min(saved, maxOffset),
      animated: false,
    });
    if (maxOffset != null) pending.current = false;
  }, [list, memory, scrollKey, scrollY, maxOffset, topInset]);

  const remember = useCallback(
    (offset: number) => memory.set(scrollKey, offset),
    [memory, scrollKey],
  );
  const onScrollBegin = useCallback(() => {
    pending.current = false;
    touched.current = true;
    scrolling.current = scrollKey;
  }, [scrollKey]);
  const onScrollEnd = useCallback(
    (event: NativeSyntheticEvent<NativeScrollEvent>) => {
      if (scrolling.current === scrollKey) remember(event.nativeEvent.contentOffset.y);
    },
    [remember, scrollKey],
  );
  const onScroll = useOffsetScrollHandler(scrollY);
  const onLayout = useCallback(
    (event: LayoutChangeEvent) => setViewport(event.nativeEvent.layout.height),
    [],
  );
  const onScrollTo = useCallback(
    (offset: number) => {
      touched.current = true;
      remember(offset);
      list.current?.scrollToOffset({ offset, animated: false });
    },
    [list, remember],
  );

  return {
    onLayout,
    scrollProps: {
      onScroll,
      onScrollBeginDrag: onScrollBegin,
      onMomentumScrollBegin: onScrollBegin,
      onScrollEndDrag: onScrollEnd,
      onMomentumScrollEnd: onScrollEnd,
      showsVerticalScrollIndicator: false,
    },
    railProps: {
      scrollY,
      top: contentTop,
      rowHeight,
      columns,
      bottom,
      inset: topInset,
      covered: TAB_BAR_HEIGHT,
      viewport,
      total,
      onScrollTo,
      onScrub,
    },
  };
}
