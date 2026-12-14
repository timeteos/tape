import { useCallback, useEffect, useRef, useState } from "react";
import type {
  LayoutChangeEvent,
  NativeScrollEvent,
  NativeSyntheticEvent,
} from "react-native";
import type { SharedValue } from "react-native-reanimated";
import { useOffsetScrollHandler } from "./CollapsingCatalog";

/**
 * Where each listing of the Library was scrolled to, in this session: one
 * offset for each (tag selection, listing, sort). The core keeps the same for
 * the rows it loads (ADR 0012, "The window"); this is the phone's side.
 */
export class ScrollMemory {
  private offsets = new Map<string, { offset: number; inset: number }>();

  /**
   * Where `key` was left, under a top of the Library of `inset` (which
   * changes with what the heading shows): the top for a listing not seen yet.
   * With rows under the heading, the distance into the list is kept, not the
   * offset: a heading of another height moves the rows with it. While the
   * heading was still partly in view the offset is kept, so that the heading
   * is as far in view.
   */
  get(key: string, inset: number): number {
    const kept = this.offsets.get(key);
    if (kept == null) return 0;
    if (kept.offset <= kept.inset) {
      return Math.min(kept.offset, inset);
    }
    return kept.offset - kept.inset + inset;
  }

  /** `offset` is the list's, under a top of the Library of `inset`. */
  set(key: string, offset: number, inset: number) {
    this.offsets.set(key, { offset, inset });
  }

  clear() {
    this.offsets.clear();
  }
}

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
 *
 * A new `toTop` puts the list at its top and keeps it there, as one that just
 * came up, whatever offset was kept: a tag's edit starts with its fields in sight.
 */
export function useCatalogListScroll({
  moveTo,
  scrollKey,
  memory,
  scrollY,
  topInset,
  contentTop,
  rowHeight,
  columns,
  bottom,
  total,
  toTop,
}: {
  moveTo: (offset: number) => void;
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
  toTop?: number;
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
  // The inset the offset was last put back under, whether the user has scrolled
  // since, and the offset to hold until the list's content has the size it
  // is put back for (it is laid out after the inset changes).
  const restoredInset = useRef(topInset);
  const touched = useRef(false);
  const wanted = useRef<number | null>(null);
  // Last native offset known to be applied to the ScrollView (starts at 0 on
  // mount, cleared whenever the user scrolls or a reused list switches keys).
  const applied = useRef<number | null>(0);
  const applyMove = useCallback(
    (offset: number, force = false) => {
      if (!force && applied.current === offset) return;
      applied.current = offset;
      moveTo(offset);
    },
    [moveTo],
  );
  useEffect(() => {
    if (restored.current !== scrollKey) {
      // A list that comes up is at the top, whatever the offset the Library kept for it.
      if (restored.current === null) {
        scrollY.set(0);
      } else {
        applied.current = null;
      }
      restored.current = scrollKey;
      pending.current = true;
      scrolling.current = null;
      touched.current = false;
      wanted.current = null;
    } else if (restoredInset.current !== topInset) {
      if (!touched.current) {
        pending.current = true;
      } else {
        // The heading changed height under a list the user scrolled: past the
        // heading, its rows stay where they are.
        const offset = scrollY.get();
        if (offset > restoredInset.current) {
          const next = offset + topInset - restoredInset.current;
          applyMove(next, true);
          memory.set(scrollKey, next, topInset);
        }
      }
    }
    restoredInset.current = topInset;
    if (!pending.current) return;
    const saved = memory.get(scrollKey, topInset);
    const offset = maxOffset == null ? saved : Math.min(saved, maxOffset);
    wanted.current = offset;
    applyMove(offset);
    if (maxOffset != null) pending.current = false;
  }, [applyMove, memory, scrollKey, scrollY, maxOffset, topInset]);

  // After the effect above, which puts back the kept offset as the list comes
  // up: the top wins, and holds while the heading takes its new height.
  useEffect(() => {
    if (toTop == null) return;
    memory.set(scrollKey, 0, restoredInset.current);
    touched.current = false;
    pending.current = true;
    wanted.current = 0;
    scrollY.set(0);
    applyMove(0);
    // Only a new `toTop` sends the list to its top, not a new listing or inset.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [toTop]);

  const remember = useCallback(
    (offset: number) => memory.set(scrollKey, offset, topInset),
    [memory, scrollKey, topInset],
  );
  const onScrollBegin = useCallback(() => {
    pending.current = false;
    touched.current = true;
    wanted.current = null;
    applied.current = null;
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
  // The content takes its new size after the inset changed: an offset put back
  // before that was held within the old size, so it is put back again.
  const onContentSizeChange = useCallback(() => {
    if (wanted.current != null && !touched.current) {
      applyMove(wanted.current, wanted.current > 0);
    }
  }, [applyMove]);
  const onScrollTo = useCallback(
    (offset: number) => {
      touched.current = true;
      wanted.current = null;
      scrolling.current = null;
      remember(offset);
      applyMove(offset, true);
    },
    [applyMove, remember],
  );

  return {
    onLayout,
    scrollProps: {
      onScroll,
      onScrollBeginDrag: onScrollBegin,
      onMomentumScrollBegin: onScrollBegin,
      onScrollEndDrag: onScrollEnd,
      onMomentumScrollEnd: onScrollEnd,
      onContentSizeChange,
      showsVerticalScrollIndicator: false,
    },
    railProps: {
      scrollY,
      top: contentTop,
      rowHeight,
      columns,
      bottom,
      inset: topInset,
      viewport,
      total,
      onScrollTo,
    },
  };
}
