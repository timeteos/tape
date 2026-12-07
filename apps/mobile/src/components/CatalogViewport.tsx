import { memo, useCallback, useEffect, useImperativeHandle, useLayoutEffect, useEffectEvent, useRef, useState, type ComponentRef, type ReactElement, type Ref } from "react";
import { StyleSheet, useWindowDimensions, View, type NativeScrollEvent, type NativeSyntheticEvent, type ScrollView, type StyleProp, type ViewStyle } from "react-native";
import Animated, { useAnimatedReaction, useSharedValue, type SharedValue } from "react-native-reanimated";
import { scheduleOnRN } from "react-native-worklets";
import type { RailDto, RailRowDto } from "@/src/tape/types";
import { useRailRows, useRailSide } from "@/src/tape/useAppSnapshot";
import { useColors } from "./theme";
import { TopInset } from "./CollapsingCatalog";
import Rail from "./Rail";
import { useCatalogListScroll, type ScrollMemory } from "./scrollMemory";

type CatalogWindow<Row> = {
  visibleStart: number;
  rows: readonly Row[];
};

type Jump = {
  offset: number;
  sequence: number;
};

/** What a rail drag shows: the list's rows at `offset`, until `landed` and its window has them. */
type Scrub = {
  offset: number;
  landed: boolean;
};

export type CatalogViewportHandle = {
  /** Scrolls to the top, animated, as a drag there would: the offset kept is the top. */
  showTop: () => void;
};

const PAGE_SIZE = 128;
const LINE_STEP = 4;
const BUFFER_LINES = 8;
/** Small buffer for the first paint so opening mounts only what is on screen plus two lines. */
const INITIAL_BUFFER_LINES = 2;
/** Header + player bar + tab bar chrome subtracted when estimating viewport before `onLayout`. */
const ESTIMATED_CHROME = 200;
function firstLineAt(offset: number, top: number, rowHeight: number) {
  "worklet";
  return Math.max(0, Math.floor((offset - top) / (LINE_STEP * rowHeight))) * LINE_STEP;
}

/**
 * A Library listing of `total` rows of one height, `columns` to a line, that
 * mounts only the lines near what it shows. `window` holds the rows loaded;
 * `onVisibleRangeChange` asks for others.
 *
 * With a `rail`, a drag along it does not move the list: a fixed set of light
 * rows over it (`renderScrubRow`, from the core's rail rows) shows each tick
 * as the finger passes it, their props changing in place, nothing mounted. On
 * release the list jumps once under them, and they go when its rows are there.
 */
export default function CatalogViewport<Row>({
  ref,
  total,
  window,
  rail,
  renderRow,
  renderScrubRow,
  renderSettledScrubRow,
  backdrop,
  rowHeight,
  columns = 1,
  topInset = 0,
  topPadding = 0,
  bottomPadding = 0,
  header,
  footer,
  empty,
  lineStyle,
  scrollKey,
  scrollMemory,
  scrollY,
  scrollToTop,
  onVisibleRangeChange,
}: {
  ref?: Ref<CatalogViewportHandle>;
  total: number;
  window: CatalogWindow<Row>;
  rail?: RailDto;
  renderRow: (row: Row | undefined, index: number) => ReactElement;
  backdrop?: ReactElement;
  /** A row as a rail drag shows it: display only, no gestures, menus or subscriptions. */
  renderScrubRow?: (row: RailRowDto | undefined, index: number) => ReactElement;
  renderSettledScrubRow?: (row: RailRowDto | undefined, index: number) => ReactElement;
  rowHeight: number;
  columns?: number;
  topInset?: number;
  topPadding?: number;
  bottomPadding?: number;
  header?: ReactElement;
  footer?: ReactElement | null;
  empty?: ReactElement;
  lineStyle?: StyleProp<ViewStyle>;
  scrollKey: string;
  scrollMemory: ScrollMemory;
  scrollY: SharedValue<number>;
  scrollToTop?: number;
  onVisibleRangeChange?: (start: number, end: number) => void;
}) {
  const side = useRailSide();
  const colors = useColors();
  const railRows = useRailRows();
  const { height: windowHeight } = useWindowDimensions();
  const list = useRef<ComponentRef<typeof ScrollView>>(null);
  const [headerHeight, setHeaderHeight] = useState(0);
  const [footerHeight, setFooterHeight] = useState(0);
  const contentTop = topInset + topPadding + (header ? headerHeight : 0);

  const [firstLine, setFirstLine] = useState(0);
  const [jump, setJump] = useState<Jump | null>(null);
  const preparing = useRef<Jump | null>(null);
  const nextOffset = useRef<number | null>(null);
  const sequence = useRef(0);
  const frame = useRef<number | null>(null);

  // The finger's offset while it is on the rail.
  const railOffset = useRef<number | null>(null);
  const [scrub, setScrub] = useState<Scrub | null>(null);
  // While a rail drag moves `scrollY` without the list, no line is mounted for it.
  const scrubbing = useSharedValue(false);

  const scrubFrame = useRef<number | null>(null);
  // The line each slot showed when last drawn.
  const [shownSlots, setShownSlots] = useState<readonly (number | null)[]>([]);
  // The overlay is mounted once the list is up and the JS thread idle, not
  // with the list's first rows.
  const [overlayMounted, setOverlayMounted] = useState(false);
  useEffect(() => {
    const idle = requestIdleCallback(() => setOverlayMounted(true));
    return () => cancelIdleCallback(idle);
  }, []);

  const prepareNextJump = useCallback(() => {
    if (frame.current != null || preparing.current != null || nextOffset.current == null) return;
    frame.current = requestAnimationFrame(() => {
      frame.current = null;
      const offset = nextOffset.current;
      if (offset == null) return;
      nextOffset.current = null;
      const target = { offset, sequence: ++sequence.current };
      preparing.current = target;
      setJump(target);
    });
  }, []);

  const moveTo = useCallback((offset: number) => {
    nextOffset.current = offset;
    prepareNextJump();
  }, [prepareNextJump]);

  useEffect(() => () => {
    if (frame.current != null) cancelAnimationFrame(frame.current);
    if (scrubFrame.current != null) cancelAnimationFrame(scrubFrame.current);
    preparing.current = null;
  }, []);

  const { onLayout, scrollProps, railProps } = useCatalogListScroll({
    moveTo,
    scrollKey,
    memory: scrollMemory,
    scrollY,
    topInset,
    contentTop,
    rowHeight,
    columns,
    bottom: bottomPadding + (footer ? footerHeight : 0),
    total,
    toTop: scrollToTop,
  });
  const viewport = railProps.viewport;
  const lineCount = Math.ceil(total / columns);
  const estimatedViewport = viewport > 0 ? viewport : Math.max(rowHeight, windowHeight - ESTIMATED_CHROME);
  const visibleLines = Math.max(1, Math.ceil(estimatedViewport / rowHeight));

  const hasBackdrop = backdrop != null;
  const reportRange = (first: number, last: number) => {
    const start = Math.max(0, Math.floor(first * columns / PAGE_SIZE) - 1);
    const end = Math.ceil(last * columns / PAGE_SIZE) + 1;
    onVisibleRangeChange?.(start * PAGE_SIZE, Math.min(total, end * PAGE_SIZE));
  };
  // The Android track backdrop already contains the loaded window. Only cross
  // to JS to prefetch a page or bind the interactive rows where scrolling ends.
  const prefetch = useRef((line: number) => {});
  useLayoutEffect(() => {
    prefetch.current = (line) => reportRange(line, line + visibleLines + LINE_STEP);
  });
  const requestPage = useCallback((line: number) => prefetch.current(line), []);
  useAnimatedReaction(
    () => {
      if (scrubbing.get()) return -1;
      const line = firstLineAt(scrollY.get(), contentTop, rowHeight);
      return hasBackdrop ? Math.floor(line / (PAGE_SIZE / 2)) * (PAGE_SIZE / 2) : line;
    },
    (line, previous) => {
      if (line < 0 || line === previous) return;
      if (hasBackdrop) scheduleOnRN(requestPage, line);
      else scheduleOnRN(setFirstLine, line);
    },
  );

  const settleTimer = useRef<ReturnType<typeof setTimeout> | null>(null);
  const cancelSettle = useCallback(() => {
    if (settleTimer.current != null) clearTimeout(settleTimer.current);
    settleTimer.current = null;
  }, []);
  useEffect(() => cancelSettle, [cancelSettle]);
  type ScrollEnd = NativeSyntheticEvent<NativeScrollEvent>;
  const endDrag = (event: ScrollEnd) => {
    scrollProps.onScrollEndDrag(event);
    if (!hasBackdrop) return;
    const line = firstLineAt(event.nativeEvent.contentOffset.y, contentTop, rowHeight);
    cancelSettle();
    settleTimer.current = setTimeout(() => setFirstLine(line), 60);
  };
  const endMomentum = (event: ScrollEnd) => {
    scrollProps.onMomentumScrollEnd(event);
    if (hasBackdrop) {
      cancelSettle();
      setFirstLine(firstLineAt(event.nativeEvent.contentOffset.y, contentTop, rowHeight));
    }
  };
  const reportVisible = useEffectEvent(() => {
    if (viewport > 0 && railOffset.current == null && preparing.current == null && nextOffset.current == null) {
      reportRange(firstLine, firstLine + visibleLines + LINE_STEP);
    }
  });
  // Also once a jump is done: one that lands on the line already shown (an
  // offset put back as the list comes up) changes no `firstLine`.
  useEffect(() => {
    reportVisible();
  }, [firstLine, visibleLines, viewport, jump]);

  // The lines under the screen at `offset`.
  const linesAt = (offset: number) => {
    const first = Math.max(0, Math.floor((offset - contentTop) / rowHeight));
    return { first, end: Math.min(lineCount, Math.ceil((offset + viewport - contentTop) / rowHeight)) };
  };

  const [idleScrub, setIdleScrub] = useState<Scrub | null>(null);
  const loadScrubRange = useEffectEvent((offset: number) => {
    const { first, end } = linesAt(offset);
    reportRange(first, end);
  });
  const refreshScrub = renderSettledScrubRow != null;
  useEffect(() => {
    if (!refreshScrub || !scrub || scrub.landed) return;
    const timer = setTimeout(() => {
      loadScrubRange(scrub.offset);
      setIdleScrub(scrub);
    }, 160);
    return () => clearTimeout(timer);
  }, [refreshScrub, scrub]);

  // At most one overlay update a frame: the latest tick wins.
  // Before `railRows` finish loading, keep the list untouched while the rail
  // tracks the finger and shows its tick label card; release jumps directly.
  const hasRailRows = railRows.length > 0;
  const selectOnRail = (offset: number) => {
    railOffset.current = offset;
    if (!hasRailRows) return;
    scrubbing.set(true);
    if (scrubFrame.current != null) return;
    scrubFrame.current = requestAnimationFrame(() => {
      scrubFrame.current = null;
      const latest = railOffset.current;
      if (latest == null) return;
      setScrub({ offset: latest, landed: false });
      scrollY.set(latest);
    });
  };
  const releaseRail = () => {
    const offset = railOffset.current;
    if (offset == null) return;
    railOffset.current = null;
    if (scrubFrame.current != null) cancelAnimationFrame(scrubFrame.current);
    scrubFrame.current = null;
    if (hasRailRows) {
      setScrub({ offset, landed: false });
      scrollY.set(offset);
    }
    railProps.onScrollTo(offset);
    const { first, end } = linesAt(offset);
    reportRange(first, end);
  };
  // The rail's handlers stay the same, so that a scroll does not render the rail again.
  const railHandlers = useRef({ select: selectOnRail, release: releaseRail });
  useLayoutEffect(() => {
    railHandlers.current = { select: selectOnRail, release: releaseRail };
  });
  const onRailSelect = useCallback((offset: number) => railHandlers.current.select(offset), []);
  const onRailRelease = useCallback(() => railHandlers.current.release(), []);

  const showJump = (target: Jump) => {
    if (preparing.current !== target) return;
    // The marker's layout arrives with the destination cells. Only now move
    // the native viewport, then let React remove the previous cells.
    list.current?.scrollTo({ y: target.offset, animated: false });
    scrollY.set(target.offset);
    cancelSettle();
    setFirstLine(firstLineAt(target.offset, contentTop, rowHeight));
    preparing.current = null;
    setJump(null);
    if (railOffset.current == null) {
      scrubbing.set(false);
      setScrub((shown) => shown && { ...shown, landed: true });
    }
    prepareNextJump();
  };

  // The overlay goes once the list is under it with its rows loaded, or as
  // soon as the list itself is touched.
  const landed = scrub != null && scrub.landed && windowCovers(window, linesAt(scrub.offset), columns, total);
  // Keep the destination covered while its first native frame is drawn.
  useEffect(() => {
    if (!landed) return;
    let frame = requestAnimationFrame(() => {
      frame = requestAnimationFrame(() => setScrub((current) => current === scrub ? null : current));
    });
    return () => cancelAnimationFrame(frame);
  }, [landed, scrub]);
  const scrubShown = scrub != null;
  const onScrollBeginDrag = scrollProps.onScrollBeginDrag;
  const onListDrag = useCallback(() => {
    cancelSettle();
    if (frame.current != null) {
      cancelAnimationFrame(frame.current);
      frame.current = null;
    }
    preparing.current = null;
    nextOffset.current = null;
    setJump(null);
    scrubbing.set(false);
    setScrub(null);
    onScrollBeginDrag();
  }, [cancelSettle, onScrollBeginDrag, scrubbing]);

  useImperativeHandle(ref, () => ({
    showTop() {
      onListDrag();
      // A scroll from code may end with no event to keep its offset from.
      scrollMemory.set(scrollKey, 0, topInset);
      list.current?.scrollTo({ y: 0, animated: true });
    },
  }), [onListDrag, scrollMemory, scrollKey, topInset]);

  const lines = new Set<number>();
  const settled = overlayMounted || firstLine > 0;
  const buffer = hasBackdrop ? 1 : settled ? BUFFER_LINES : INITIAL_BUFFER_LINES;
  const step = settled ? LINE_STEP : 0;
  const include = (first: number, before: number, after: number) => {
    const end = Math.min(lineCount, first + visibleLines + step + after);
    for (let line = Math.max(0, first - before); line < end; line++) lines.add(line);
  };
  include(firstLine, buffer, buffer);
  if (jump) include(firstLineAt(jump.offset, contentTop, rowHeight), 0, 0);
  const slots = slotsOf(lines, shownSlots);
  if (slots !== shownSlots) setShownSlots(slots);

  const rowAt = useCallback((index: number) => window.rows[index - window.visibleStart], [window]);
  const railRowAt = useCallback((index: number) => findRailRow(railRows, index), [railRows]);

  const renderLightRow = useCallback((index: number) => renderScrubRow?.(railRowAt(index), index), [railRowAt, renderScrubRow]);
  return (
    <View style={styles.viewport} onLayout={onLayout}>
      <Animated.ScrollView
        ref={list}
        {...scrollProps}
        onScrollBeginDrag={onListDrag}
        onScrollEndDrag={endDrag}
        onMomentumScrollBegin={() => { cancelSettle(); scrollProps.onMomentumScrollBegin(); }}
        onMomentumScrollEnd={endMomentum}
        removeClippedSubviews={false}
        keyboardShouldPersistTaps="handled"
        scrollEventThrottle={16}
      >
        <TopInset height={topInset + topPadding} />
        {header && <View onLayout={(event) => setHeaderHeight(event.nativeEvent.layout.height)}>{header}</View>}
        {lineCount === 0 ? empty : (
          <View style={{ height: lineCount * rowHeight }}>
            {backdrop}
            {slots.map((line, slot) => line == null ? null : (
              <MemoizedLine
                key={slot}
                line={line}
                total={total}
                columns={columns}
                rowHeight={rowHeight}
                lineStyle={lineStyle}
                rowAt={rowAt}
                renderRow={renderRow}
                lightRow={hasRailRows && renderScrubRow ? renderLightRow : undefined}
              />
            ))}
          </View>
        )}
        {footer && <View onLayout={(event) => setFooterHeight(event.nativeEvent.layout.height)}>{footer}</View>}
        <TopInset height={bottomPadding} />
        {jump && <View key={jump.sequence} style={styles.marker} onLayout={() => showJump(jump)} />}
      </Animated.ScrollView>
      {overlayMounted && rail && renderScrubRow && railRows.length > 0 && lineCount > 0 && (
        <ScrubOverlay
          offset={scrubShown ? scrub.offset : null}
          blocking={scrubShown && !scrub.landed}
          slots={visibleLines + 1}
          lineCount={lineCount}
          total={total}
          columns={columns}
          rowHeight={rowHeight}
          contentTop={contentTop}
          lineStyle={lineStyle}
          background={colors.background}
          rowAt={railRowAt}
          renderRow={idleScrub === scrub && scrub && renderSettledScrubRow ? renderSettledScrubRow : renderScrubRow}
        />
      )}
      {rail && <Rail rail={rail} side={side} {...railProps} onScrollTo={onRailSelect} onRelease={onRailRelease} />}
    </View>
  );
}

/**
 * The line each slot shows. A line still shown keeps its slot; one coming in
 * takes the slot of one that left, which React updates in place instead of
 * mounting a line (on a slow phone, mounting rows cannot keep up with a fling).
 */
function slotsOf(lines: ReadonlySet<number>, shown: readonly (number | null)[]) {
  const slots = shown.map((line) => line != null && lines.has(line) ? line : null);
  const kept = new Set(slots);
  let free = 0;
  for (const line of lines) {
    if (kept.has(line)) continue;
    while (slots[free] != null) free++;
    slots[free++] = line;
  }
  return slots.length === shown.length && slots.every((line, i) => line === shown[i]) ? shown : slots;
}

function windowCovers<Row>(
  window: CatalogWindow<Row>,
  lines: { first: number; end: number },
  columns: number,
  total: number,
) {
  const first = lines.first * columns;
  const end = Math.min(total, lines.end * columns);
  return window.visibleStart <= first && window.visibleStart + window.rows.length >= end;
}

function CatalogLine<Row>({
  line, total, columns, rowHeight, lineStyle, rowAt, renderRow, lightRow,
}: {
  line: number;
  total: number;
  columns: number;
  rowHeight: number;
  lineStyle: StyleProp<ViewStyle>;
  lightRow?: (index: number) => ReactElement | undefined;
  rowAt: (index: number) => Row | undefined;
  renderRow: (row: Row | undefined, index: number) => ReactElement;
}) {
  const first = line * columns;
  return (
    <View style={[styles.line, lineStyle, { top: line * rowHeight, height: rowHeight }]}>
      {Array.from({ length: Math.min(columns, total - first) }, (_, column) => {
        const index = first + column;
        const row = rowAt(index);
        return (
          <View style={columns === 1 ? styles.single : undefined} key={column}>
            {row === undefined && lightRow ? lightRow(index) : renderRow(row, index)}
          </View>
        );
      })}
    </View>
  );
}

const MemoizedLine = memo(CatalogLine) as typeof CatalogLine;

/**
 * The rows a rail drag shows: one slot per line of the screen, mounted once
 * and kept, each showing the line under it at `offset`. A new tick changes
 * the slots' rows in place; hidden, not unmounted, without an `offset`.
 */
const ScrubOverlay = memo(function ScrubOverlay({
  offset, blocking, slots, lineCount, total, columns, rowHeight, contentTop, lineStyle, background, rowAt, renderRow,
}: {
  offset: number | null;
  blocking: boolean;
  slots: number;
  lineCount: number;
  total: number;
  columns: number;
  rowHeight: number;
  contentTop: number;
  lineStyle: StyleProp<ViewStyle>;
  background: string;
  rowAt: (index: number) => RailRowDto | undefined;
  renderRow: (row: RailRowDto | undefined, index: number) => ReactElement;
}) {
  const shown = offset ?? 0;
  const first = Math.max(0, Math.floor((shown - contentTop) / rowHeight));
  return (
    <View
      pointerEvents={blocking ? "auto" : "none"}
      style={[StyleSheet.absoluteFill, { backgroundColor: background }, offset == null && styles.hidden]}
    >
      {Array.from({ length: slots }, (_, slot) => {
        const line = first + slot;
        return (
          <MemoizedScrubLine
            key={slot}
            line={line < lineCount ? line : -1}
            top={contentTop + line * rowHeight - shown}
            total={total}
            columns={columns}
            rowHeight={rowHeight}
            lineStyle={lineStyle}
            rowAt={rowAt}
            renderRow={renderRow}
          />
        );
      })}
    </View>
  );
});

const MemoizedScrubLine = memo(function ScrubLine({
  line, top, total, columns, rowHeight, lineStyle, rowAt, renderRow,
}: {
  line: number;
  top: number;
  total: number;
  columns: number;
  rowHeight: number;
  lineStyle: StyleProp<ViewStyle>;
  rowAt: (index: number) => RailRowDto | undefined;
  renderRow: (row: RailRowDto | undefined, index: number) => ReactElement;
}) {
  const first = line * columns;
  return (
    <View style={[styles.line, lineStyle, { top, height: rowHeight }, line < 0 && styles.hidden]}>
      {Array.from({ length: columns }, (_, column) => {
        const index = first + column;
        const shown = line >= 0 && index < total;
        return (
          <View style={[columns === 1 && styles.single, !shown && styles.invisible]} key={column}>
            {renderRow(shown ? rowAt(index) : undefined, index)}
          </View>
        );
      })}
    </View>
  );
});

function findRailRow(rows: readonly RailRowDto[], index: number) {
  let start = 0;
  let end = rows.length;
  while (start < end) {
    const middle = Math.floor((start + end) / 2);
    const entry = rows[middle];
    if (entry.index === index) return entry;
    if (entry.index < index) start = middle + 1;
    else end = middle;
  }
}

const styles = StyleSheet.create({
  viewport: { flex: 1 },
  line: { position: "absolute", left: 0, right: 0, flexDirection: "row" },
  single: { flex: 1 },
  marker: { position: "absolute", width: 1, height: 1, opacity: 0 },
  hidden: { display: "none" },
  invisible: { opacity: 0 },
});
