import React, {
  startTransition,
  useCallback,
  useEffect,
  useLayoutEffect,
  useMemo,
  useRef,
  useState,
} from "react";
import { FlatList, Modal, Pressable, StyleSheet, View } from "react-native";
import { Image } from "expo-image";
import { Text } from "./Text";
import { GestureDetector, usePanGesture } from "react-native-gesture-handler";
import Animated, {
  Easing,
  cancelAnimation,
  useAnimatedStyle,
  useSharedValue,
  withTiming,
  type SharedValue,
} from "react-native-reanimated";
import { SafeAreaView, useSafeAreaInsets } from "react-native-safe-area-context";
import { scheduleOnRN } from "react-native-worklets";

import type { RepeatDto, TracklistVersion } from "tape-mobile-bridge";
import { act } from "@/src/components/Downloads";
import { tapeMobileClient } from "@/src/tape/client";
import { formatTime } from "@/src/tape/format";
import type { PlayerDto, TracklistDto, TracklistEntryDto } from "@/src/tape/types";
import { artworkUri, sameArtwork } from "@/src/tape/artwork";
import type { OpenPage } from "@/src/navigation/routes";
import PlayerClose, { PLAYER_TOP_HEIGHT } from "./PlayerClose";
import Fade from "./Fade";
import SharedIcon from "./SharedIcon";
import SwipeRow, { REMOVE_WAIT_MS, closeSwipedRow, restoreRemovedRow } from "./SwipeRow";
import Transport from "./Transport";
import { fonts, makeStyles, useColors } from "./theme";

const ROW_HEIGHT = 56;
/** A row's cover, in dp. */
export const ROW_ARTWORK_SIZE = 40;
/** The repeat modes, as the button reads them out, and the one a tap turns to. */
const REPEAT_LABELS: Record<RepeatDto, string> = { off: "Repeat off", all: "Repeat all", one: "Repeat one" };
const NEXT_REPEAT: Record<RepeatDto, RepeatDto> = { off: "all", all: "one", one: "off" };
const HEADER_HEIGHT = 48;
/** Rows the core sends in one page (a page follows the current track by default). */
const PAGE_ROWS = 50;
/** Rows asked for before the first one on screen. */
const LEAD_ROWS = 10;
/** Rows the list draws past each edge of the screen. */
const DRAW_ROWS = 12;
/** FlatList virtualization parameters (initial batch, incremental batch, window in viewports). */
const INITIAL_ROWS = 18;
const BATCH_ROWS = 14;
const WINDOW_SIZE = 5;
/** The name the rows' swipes go by: put away, the list closes only its own. */
const SWIPE_LIST = "tracklist";
/** The width of a row's grip, which drags it, at its start. */
const GRIP_WIDTH = 40;
/** The finger's travel, in px, that the drag reports to the page at a time. */
const DRAG_STEP = 8;
/** Near this distance from an edge of the list, a dragged row scrolls it. */
const SCROLL_EDGE = 56;
/** The fastest a dragged row scrolls the list, in px per frame. */
const SCROLL_SPEED = 12;
const FRAME_MS = 16;
/**
 * How far a drag may scroll the list from where it started: past the rows
 * the list draws, the row the finger holds would be dropped from it, and
 * the drag with it.
 */
const SCROLL_REACH = ROW_HEIGHT * (DRAW_ROWS - 2);
/** How long a dropped row shows in its new place without the core's answer. */
const SWAP_WAIT_MS = 3000;
/** Duration of the smooth height collapse closing a removed track's gap. */
const REMOVE_COLLAPSE_MS = 240;
const REMOVE_EASING = Easing.out(Easing.cubic);
/** Put away, the list goes back to the current entry once it has faded out. */
const HIDDEN_SCROLL_MS = 300;

type Role = "history" | "current" | "queue" | "next";
type Segment = { role: Role; label: string; start: number; count: number };
/** The list's order: History, Now playing, Queue and Next up, each under a header. */
type Layout = {
  segments: Segment[];
  count: number;
  /** The current entry's tape index, or -1 when nothing is current. */
  cur: number;
  total: number;
  /** Entries in Queue (`cur + 1 .. cur + 1 + queue`). */
  queue: number;
};
type Item =
  | { kind: "header"; segment: Segment }
  | { kind: "row"; role: Role; position: number };

function buildLayout(tracklist: TracklistDto): Layout {
  const cur = tracklist.head ?? -1;
  const total = tracklist.totalCount;
  const queueStart = cur + 1;
  const queue = Math.min(tracklist.queueLen, Math.max(0, total - queueStart));
  const nextStart = queueStart + queue;
  const sections: [Role, string, number][] = [
    ["history", "History", Math.max(0, cur)],
    ["current", "Now playing", cur >= 0 && cur < total ? 1 : 0],
    ["queue", "Queue", queue],
    ["next", "Next up", Math.max(0, total - nextStart)],
  ];
  const segments: Segment[] = [];
  let count = 0;
  for (const [role, label, rows] of sections) {
    if (rows === 0) continue;
    segments.push({ role, label, start: count, count: rows });
    count += 1 + rows;
  }
  return { segments, count, cur, total, queue };
}

function rowPosition(layout: Layout, segment: Segment, listIndex: number) {
  const i = listIndex - segment.start - 1;
  switch (segment.role) {
    case "history":
      return i;
    case "current":
      return layout.cur;
    case "queue":
      return layout.cur + 1 + i;
    case "next":
      return layout.cur + 1 + layout.queue + i;
  }
}

/** The list index of the row at a tape position, or -1. */
function indexOf(layout: Layout, position: number) {
  for (const segment of layout.segments) {
    const first = rowPosition(layout, segment, segment.start + 1);
    if (position >= first && position < first + segment.count) {
      return segment.start + 1 + position - first;
    }
  }
  return -1;
}

/** Where a list index starts, in px from the top of the list. */
function offsetOf(layout: Layout, listIndex: number) {
  let top = 0;
  for (const segment of layout.segments) {
    if (listIndex <= segment.start) return top;
    if (listIndex <= segment.start + segment.count) {
      return top + HEADER_HEIGHT + (listIndex - segment.start - 1) * ROW_HEIGHT;
    }
    top += HEADER_HEIGHT + segment.count * ROW_HEIGHT;
  }
  return top;
}

/** The tape position of the row at `y` px from the top of the list; on a header, the row under it. */
function positionAtY(layout: Layout, y: number) {
  let top = 0;
  for (const segment of layout.segments) {
    const bottom = top + HEADER_HEIGHT + segment.count * ROW_HEIGHT;
    if (y < bottom) {
      const row = Math.max(0, Math.floor((y - top - HEADER_HEIGHT) / ROW_HEIGHT));
      return rowPosition(layout, segment, segment.start + 1 + row);
    }
    top = bottom;
  }
  return layout.total - 1;
}

/**
 * Where the row at `from` can be dropped: on its side of the current entry,
 * which the core never swaps.
 */
function dropTarget(layout: Layout, from: number, position: number) {
  const [first, last] = from < layout.cur ? [0, layout.cur - 1] : [layout.cur + 1, layout.total - 1];
  return Math.max(first, Math.min(last, position));
}

/** The rows at `from` and `to` trading places, as a drop makes them. */
type Swap = { from: number; to: number };

/** The tape position whose entry shows at `position` while `swap` is under way. */
function shownPosition(swap: Swap | null, position: number) {
  if (swap == null) return position;
  if (position === swap.to) return swap.from;
  if (position === swap.from) return swap.to;
  return position;
}

/** A swap sent at `version`, shown until the core's next version answers it. */
type Dropped = Swap & { version: TracklistVersion };

/**
 * A row held by its grip, over the row at `to`, which takes its place until
 * the drop. The swap is sent at the version the drag started on: a tracklist
 * that changed meanwhile drops it.
 */
type Drag = Swap & {
  version: TracklistVersion;
  entry: TracklistEntryDto;
  role: Role;
  /** The row's top in the list's frame, when it was taken. */
  top: number;
  /** The row's middle, in px from the top of the list, when it was taken. */
  middle: number;
  /** The list's scroll when the row was taken. */
  scrollStart: number;
  /** How far the finger has gone since. */
  travel: number;
};

/**
 * What a row's grip calls, from the gesture's thread, and the finger's
 * travel. Only the grip that took the row moves and drops it, whatever
 * another finger does on another grip.
 */
type DragControl = {
  /** The slot of the grip that holds the row, or -1: one grip at a time, claimed on the gesture's thread. */
  owner: SharedValue<number>;
  travel: SharedValue<number>;
  step: SharedValue<number>;
  start: (slot: number, rowTop: number) => void;
  move: (travel: number) => void;
  end: (canceled: boolean, travel: number) => void;
};

/**
 * In-flight removal animation: freezes the rendered tracklist on `frozen`
 * while the removed row (and its section header when emptying) collapses its
 * height to 0 in normal flex flow, and `removeTracklistEntry` runs in parallel.
 * Once both the collapse animation and the core update finish, the new
 * tracklist unfreezes with zero sibling transforms to reset.
 */
type ActiveRemoval = {
  token: number;
  frozen: TracklistDto;
  rowIndex: number;
  headerIndex: number;
  done: boolean;
};

/** Where the held row would be dropped, with the list scrolled to `scrollY`. */
function heldTarget(layout: Layout, held: Drag, scrollY: number) {
  const y = held.middle + held.travel + scrollY - held.scrollStart;
  return dropTarget(layout, held.from, positionAtY(layout, y));
}

function itemAt(layout: Layout, listIndex: number): Item {
  const segment =
    layout.segments.find((s) => listIndex < s.start + 1 + s.count) ??
    layout.segments[layout.segments.length - 1];
  if (listIndex === segment.start) return { kind: "header", segment };
  return {
    kind: "row",
    role: segment.role,
    position: rowPosition(layout, segment, listIndex),
  };
}

/**
 * Stable React keys for loaded tape rows so deleting a row unmounts only that
 * row instead of shifting `source` props across every `<Image>` below it.
 */
function buildRowKeys(tracklist: TracklistDto): Map<number, string> {
  const keys = new Map<number, string>();
  const seen = new Map<string, number>();
  for (const row of tracklist.rows) {
    const count = seen.get(row.id) ?? 0;
    seen.set(row.id, count + 1);
    keys.set(row.position, `occ-${row.id}-${count}`);
  }
  return keys;
}

function itemKey(layout: Layout, rowKeys: Map<number, string>, listIndex: number) {
  const item = itemAt(layout, listIndex);
  if (item.kind === "header") return `header-${item.segment.role}`;
  return rowKeys.get(item.position) ?? `tape-${item.position}`;
}

/** The current entry's section, or the queue's when none is current. */
function currentSegment(layout: Layout) {
  return (
    layout.segments.find((s) => s.role === "current") ??
    layout.segments.find((s) => s.role === "queue") ??
    null
  );
}

/** Where the list opens: on the current entry, or the queue when none is. */
function startPosition(layout: Layout) {
  return currentSegment(layout)?.start ?? 0;
}

/** The entries a row can trade places with; the current entry never moves. */
function neighbours(layout: Layout, role: Role, position: number) {
  if (role === "current") return { up: null, down: null };
  return {
    up: position > 0 && position - 1 !== layout.cur ? position - 1 : null,
    down: position + 1 < layout.total && position + 1 !== layout.cur ? position + 1 : null,
  };
}

/** The entry at a tape position, or null while its page is not loaded. */
export function entryAt(tracklist: TracklistDto, position: number) {
  return position >= tracklist.visibleStart && position < tracklist.visibleEnd
    ? tracklist.rows[position - tracklist.visibleStart]
    : null;
}

/** Whether `id` is still the entry at `position`: what a row showed, when it acts. */
function stillAt(tracklist: TracklistDto, position: number, id: string) {
  return entryAt(tracklist, position)?.id === id;
}

/** Whether the tape page is the one that follows the current track. */
function following(tracklist: TracklistDto) {
  const head = tracklist.head ?? 0;
  return (
    tracklist.visibleStart === Math.max(0, head - PAGE_ROWS) &&
    tracklist.visibleEnd === Math.min(tracklist.totalCount, head + PAGE_ROWS + 1)
  );
}

type Actions = {
  version: TracklistVersion;
  position: number;
  up: number | null;
  down: number | null;
  title: string;
};

/**
 * The Tracklist page: what was played, what plays and what is to come, and
 * the player's buttons under it. A row's grip drags it onto another row on
 * its side of the current entry, and the two trade places.
 */
function Tracklist({
  shown,
  compact = false,
  tracklist,
  player,
  onBack,
  onMinimize,
  onOpenPage,
}: {
  /** Whether it is on screen: it stays drawn, unseen, while Now playing shows. */
  shown: boolean;
  /** Matches Now playing's compact Transport height on short screens. */
  compact?: boolean;
  tracklist: TracklistDto;
  player: PlayerDto | null;
  onBack: () => void;
  /** The down button: the player closes into the bar above the tab bar. */
  onMinimize: () => void;
  onOpenPage: OpenPage;
}) {
  const colors = useColors();
  const styles = useStyles();
  const [removal, setRemoval] = useState<ActiveRemoval | null>(null);
  const removalRef = useRef<ActiveRemoval | null>(null);
  const removalToken = useRef(0);

  // Freeze the list on the pre-removal snapshot while the removed row's height
  // collapses to 0; unfreeze once both the collapse and core answer are ready
  // so only the deleted entry unmounts while surviving rows keep their views
  // and decoded artwork bitmaps untouched.
  const activeRemoval =
    removal != null && !(removal.done && tracklist.version !== removal.frozen.version)
      ? removal
      : null;
  useEffect(() => {
    if (removal != null && activeRemoval == null) {
      // eslint-disable-next-line react-hooks/set-state-in-effect
      setRemoval(null);
    }
  }, [removal, activeRemoval]);
  const shownTracklist = activeRemoval != null ? activeRemoval.frozen : tracklist;
  const layout = useMemo(() => buildLayout(shownTracklist), [shownTracklist]);
  const rowKeys = useMemo(() => buildRowKeys(shownTracklist), [shownTracklist]);
  const list = useRef<FlatList<number>>(null);
  const [actions, setActions] = useState<Actions | null>(null);
  const paused = player?.status !== "playing";

  // The list covers the whole tracklist; the core loads a page of it around
  // what is on screen.
  const latest = useRef({ tracklist, shownTracklist, layout, shown });
  useLayoutEffect(() => {
    latest.current = { tracklist, shownTracklist, layout, shown };
    removalRef.current = activeRemoval;
  });

  // The page follows the current track while the page is open and after.
  useEffect(() => {
    act(() => tapeMobileClient.readTracklistPage(null));
    return () => {
      tapeMobileClient.readTracklistPage(null).catch(() => {});
    };
  }, []);
  const viewable = useRef<{ first: number; last: number } | null>(null);
  const requested = useRef<string | null>(null);
  const { visibleStart, visibleEnd } = tracklist;
  useEffect(() => {
    // A page arrived (or the window moved): ask again if still needed.
    requested.current = null;
  }, [visibleStart, visibleEnd]);
  const ensurePages = useCallback(() => {
    const range = viewable.current;
    // Unseen, the list asks for nothing: the page follows the current track.
    if (range == null || !latest.current.shown) return;
    const { tracklist: t, layout: l } = latest.current;
    let span: [number, number] | null = null;
    for (const segment of l.segments) {
      const first = Math.max(range.first, segment.start + 1);
      const last = Math.min(range.last, segment.start + segment.count);
      if (first > last) continue;
      const startPos = rowPosition(l, segment, first);
      const endPos = rowPosition(l, segment, last);
      span = [
        Math.min(span?.[0] ?? startPos, startPos),
        Math.max(span?.[1] ?? endPos, endPos),
      ];
    }
    if (span == null) return;
    const loaded = span[0] >= t.visibleStart && span[1] < t.visibleEnd;
    if (loaded) return;
    const head = t.head ?? 0;
    const start =
      span[0] >= head - PAGE_ROWS && span[1] <= head + PAGE_ROWS
        ? null
        : Math.max(0, span[0] - LEAD_ROWS);
    const key = String(start);
    if (requested.current === key) return;
    requested.current = key;
    act(() => tapeMobileClient.readTracklistPage(start));
  }, []);
  useEffect(ensurePages, [ensurePages, tracklist]);
  // The rows on screen, kept for "Current" to show only where it has
  // somewhere to go: the current section scrolled away.
  const [onScreen, setOnScreen] = useState<{ first: number; last: number } | null>(null);
  const onViewableItemsChanged = useCallback(
    ({ viewableItems }: { viewableItems: { index?: number | null }[] }) => {
      const indices = viewableItems
        .map((v) => v.index)
        .filter((i): i is number => i != null);
      if (indices.length === 0) {
        setOnScreen(null);
        return;
      }
      const range = { first: Math.min(...indices), last: Math.max(...indices) };
      viewable.current = range;
      ensurePages();
      setOnScreen((shown) =>
        shown != null && shown.first === range.first && shown.last === range.last ? shown : range,
      );
    },
    [ensurePages],
  );
  const target = currentSegment(layout);
  const away =
    onScreen != null &&
    target != null &&
    (target.start + target.count < onScreen.first || target.start > onScreen.last);

  // Mark the height collapse complete after REMOVE_COLLAPSE_MS, and restore if
  // the core never answers within REMOVE_WAIT_MS.
  const activeRemovalToken = activeRemoval?.token ?? 0;
  useEffect(() => {
    if (activeRemovalToken === 0) return;
    const finishTimer = setTimeout(() => {
      setRemoval((current) =>
        current != null && current.token === activeRemovalToken
          ? { ...current, done: true }
          : current,
      );
    }, REMOVE_COLLAPSE_MS);
    const fallbackTimer = setTimeout(() => {
      setRemoval((current) =>
        current != null && current.token === activeRemovalToken ? null : current,
      );
    }, REMOVE_WAIT_MS);
    return () => {
      clearTimeout(finishTimer);
      clearTimeout(fallbackTimer);
    };
  }, [activeRemovalToken]);

  // Restore any swiped row once no collapse is active (e.g. Clear or timeout).
  useEffect(() => {
    if (activeRemoval == null) restoreRemovedRow(SWIPE_LIST);
  }, [shownTracklist.version, activeRemoval]);

  // Rows act at the version last drawn: a skip changes the version, and rows
  // that do not take it as a prop are not drawn again. A row that no longer
  // shows the entry it acted on (a late swipe, say) does nothing.
  const onPlay = useCallback((position: number, id: string) => {
    const { tracklist: t } = latest.current;
    if (!stillAt(t, position, id)) return;
    act(() => tapeMobileClient.activateTracklistEntry(t.version, position, true));
  }, []);
  const onSwap = useCallback(
    (version: TracklistVersion, first: number, second: number) =>
      act(() => tapeMobileClient.swapTracklistEntries(version, first, second)),
    [],
  );
  const startRemoval = useCallback((version: TracklistVersion, position: number) => {
    if (removalRef.current != null) return;
    const { shownTracklist: t, layout: l } = latest.current;
    const rowIndex = indexOf(l, position);
    const segment =
      rowIndex < 0
        ? null
        : l.segments.find((s) => rowIndex > s.start && rowIndex <= s.start + s.count) ?? null;
    act(() => tapeMobileClient.removeTracklistEntry(version, position));
    if (rowIndex < 0 || segment == null) return;
    const next: ActiveRemoval = {
      token: ++removalToken.current,
      frozen: t,
      rowIndex,
      headerIndex: segment.count === 1 ? segment.start : -1,
      done: false,
    };
    removalRef.current = next;
    setRemoval(next);
  }, []);
  const onRemove = useCallback(
    (version: TracklistVersion, position: number) => startRemoval(version, position),
    [startRemoval],
  );
  const onRowSwap = useCallback(
    (first: number, second: number, id: string) => {
      const { tracklist: t } = latest.current;
      if (stillAt(t, first, id)) onSwap(t.version, first, second);
    },
    [onSwap],
  );
  const onRowRemove = useCallback(
    (position: number, id: string) => {
      const { shownTracklist: t } = latest.current;
      if (stillAt(t, position, id)) startRemoval(t.version, position);
    },
    [startRemoval],
  );
  const onActions = useCallback((target: Omit<Actions, "version">, id: string) => {
    const { shownTracklist: t } = latest.current;
    if (stillAt(t, target.position, id)) setActions({ ...target, version: t.version });
  }, []);
  // Positions are those of the tracklist version the sheet was opened on.
  const stale = actions != null && actions.version !== tracklist.version;
  useEffect(() => {
    // eslint-disable-next-line react-hooks/set-state-in-effect
    if (stale) setActions(null);
  }, [stale]);

  // A row dragged by its grip. The state draws it; the ref is what the
  // gesture's callbacks and the scrolling read between renders.
  const [drag, setDrag] = useState<Drag | null>(null);
  const dragging = useRef<Drag | null>(null);
  const frame = useRef<React.ComponentRef<typeof View>>(null);
  const frameBox = useRef({ top: 0, height: 0 });
  const scrollY = useRef(0);
  const updateDrag = useCallback((next: Drag | null) => {
    dragging.current = next;
    setDrag(next);
  }, []);
  const owner = useSharedValue(-1);
  const travel = useSharedValue(0);
  const step = useSharedValue(0);

  const retarget = useCallback(() => {
    const held = dragging.current;
    if (held == null) return;
    const to = heldTarget(latest.current.layout, held, scrollY.current);
    if (to !== held.to) updateDrag({ ...held, to });
  }, [updateDrag]);

  const [dropped, setDropped] = useState<Dropped | null>(null);
  const control = useMemo<DragControl>(
    () => ({
      owner,
      travel,
      step,
      start: (position, rowTop) => {
        const { tracklist: t, layout: l } = latest.current;
        const entry = entryAt(t, position);
        const index = indexOf(l, position);
        const item = index < 0 ? null : itemAt(l, index);
        if (entry == null || item?.kind !== "row") return;
        updateDrag({
          from: position,
          to: position,
          version: t.version,
          entry,
          role: item.role,
          top: rowTop - frameBox.current.top,
          middle: offsetOf(l, index) + ROW_HEIGHT / 2,
          scrollStart: scrollY.current,
          travel: 0,
        });
      },
      move: (distance) => {
        const held = dragging.current;
        if (held == null) return;
        dragging.current = { ...held, travel: distance };
        retarget();
      },
      end: (canceled, distance) => {
        const held = dragging.current;
        if (held == null) return;
        updateDrag(null);
        // Dropped where the finger let go, not where it last stepped.
        const to = heldTarget(latest.current.layout, { ...held, travel: distance }, scrollY.current);
        if (!canceled && to !== held.from) {
          const { from, version } = held;
          setDropped({ from, to, version });
          act(() => tapeMobileClient.swapTracklistEntries(version, from, to));
        }
      },
    }),
    [owner, travel, step, updateDrag, retarget],
  );

  // Near an edge, the dragged row scrolls the list, as far as the list keeps
  // the row the finger holds.
  const held = drag != null;
  useEffect(() => {
    if (!held) return;
    const timer = setInterval(() => {
      const current = dragging.current;
      if (current != null) {
        const top = current.top + current.travel;
        const { height } = frameBox.current;
        const speed =
          top < SCROLL_EDGE
            ? -SCROLL_SPEED * Math.min(1, (SCROLL_EDGE - top) / SCROLL_EDGE)
            : top + ROW_HEIGHT > height - SCROLL_EDGE
              ? SCROLL_SPEED * Math.min(1, (top + ROW_HEIGHT - height + SCROLL_EDGE) / SCROLL_EDGE)
              : 0;
        if (speed !== 0) {
          const { layout: l } = latest.current;
          const end = Math.max(0, offsetOf(l, l.count) - height);
          const lowest = Math.max(0, current.scrollStart - SCROLL_REACH);
          const highest = Math.min(end, current.scrollStart + SCROLL_REACH);
          const offset = Math.max(lowest, Math.min(highest, scrollY.current + speed));
          if (offset !== scrollY.current) list.current?.scrollToOffset({ offset, animated: false });
        }
      }
    }, FRAME_MS);
    return () => clearInterval(timer);
  }, [held]);

  // A dropped row shows in its place until the core's next version, which
  // has it there; a swap the core refused leaves the version as it was.
  if (dropped != null && dropped.version !== tracklist.version) setDropped(null);
  useEffect(() => {
    if (dropped == null) return;
    const timer = setTimeout(() => setDropped(null), SWAP_WAIT_MS);
    return () => clearTimeout(timer);
  }, [dropped]);
  const swap: Swap | null = drag ?? dropped;

  const positions = useMemo(
    () => Array.from({ length: layout.count }, (_, i) => i),
    [layout.count],
  );
  // Shown again, it opens on the current track, as when first drawn; put
  // away, it lets go of its sheet and of a row open on its buttons, and the
  // page follows the current track again, for Now playing's covers.
  const [wasShown, setWasShown] = useState(shown);
  if (shown !== wasShown) {
    setWasShown(shown);
    if (!shown) setActions(null);
  }
  const firstShown = useRef(true);
  useEffect(() => {
    if (firstShown.current) {
      firstShown.current = false;
      return;
    }
    if (!following(latest.current.tracklist)) {
      act(() => tapeMobileClient.readTracklistPage(null));
    }
    if (shown) {
      list.current?.scrollToIndex({ index: startPosition(latest.current.layout), animated: false });
    } else {
      closeSwipedRow(SWIPE_LIST);
    }
  }, [shown]);
  // Hidden, it keeps on the current entry, for it to open there drawn. Put
  // away, it waits for its fade to end, not to jump under it.
  useEffect(() => {
    if (shown) return;
    const timer = setTimeout(
      () => list.current?.scrollToIndex({ index: startPosition(layout), animated: false }),
      HIDDEN_SCROLL_MS,
    );
    return () => clearTimeout(timer);
  }, [shown, layout]);
  // Shown on the current entry, it follows it as tracks pass.
  const followed = useRef({ shown, away: false });
  useEffect(() => {
    const { shown: wasShown, away: wasAway } = followed.current;
    if (!wasShown || wasAway || !latest.current.shown) return;
    list.current?.scrollToIndex({ index: startPosition(latest.current.layout), animated: true });
  }, [layout.cur]);
  const goToCurrent = () => {
    if (!following(tracklist)) {
      act(() => tapeMobileClient.readTracklistPage(null));
    }
    list.current?.scrollToIndex({ index: startPosition(layout), animated: true });
  };
  const renderItem = useCallback(
    ({ item: listIndex }: { item: number }) => {
      const item = itemAt(layout, listIndex);
      if (item.kind === "header") {
        return (
          <SectionHeader
            segment={item.segment}
            collapsing={activeRemoval?.headerIndex === listIndex}
          />
        );
      }
      const entry = entryAt(shownTracklist, shownPosition(swap, item.position));
      if (entry == null) return <PlaceholderRow position={listIndex} />;
      const around = neighbours(layout, item.role, item.position);
      return (
        <TracklistRow
          entry={entry}
          role={item.role}
          up={around.up}
          down={around.down}
          // Only the current row shows it.
          paused={item.role === "current" && paused}
          slot={item.position}
          collapsing={activeRemoval?.rowIndex === listIndex}
          // The place the held row would be dropped.
          gap={drag != null && item.position === drag.to}
          drag={item.role === "current" ? null : control}
          onPlay={onPlay}
          onActions={onActions}
          onSwap={onRowSwap}
          onRemove={onRowRemove}
        />
      );
    },
    [
      layout,
      shownTracklist,
      paused,
      swap,
      drag,
      control,
      activeRemoval,
      onPlay,
      onActions,
      onRowSwap,
      onRowRemove,
    ],
  );
  const keyExtractor = useCallback(
    (listIndex: number) => itemKey(layout, rowKeys, listIndex),
    [layout, rowKeys],
  );
  useEffect(() => {
    followed.current = { shown, away };
  });
  // The buttons lie over the list's bottom, which scrolls out from under them.
  const [transportHeight, setTransportHeight] = useState(0);
  const empty = layout.count === 0;
  return (
    <SafeAreaView style={styles.screen} edges={["top", "bottom", "left", "right"]}>
      <View style={styles.header}>
        <View style={styles.headerText}>
          <Text accessibilityRole="header" style={styles.headerTitle}>
            Tracklist
          </Text>
        </View>
        {/* Kept in place when hidden, for the header not to move. */}
        <Pressable
          accessibilityRole="button"
          accessibilityLabel="Scroll to the current track"
          accessibilityElementsHidden={!away}
          importantForAccessibility={away ? "auto" : "no-hide-descendants"}
          disabled={!away}
          onPress={goToCurrent}
          style={({ pressed }) => [styles.currentButton, !away && styles.hidden, pressed && styles.pressed]}
        >
          <Text style={styles.link}>Current</Text>
        </Pressable>
        {/* Off, then the whole tracklist, then the current track, then off. */}
        <Pressable
          accessibilityRole="button"
          accessibilityLabel={REPEAT_LABELS[tracklist.repeat]}
          accessibilityHint="Changes the repeat mode"
          accessibilityState={{ selected: tracklist.repeat !== "off" }}
          onPress={() => act(() => tapeMobileClient.setRepeat(NEXT_REPEAT[tracklist.repeat]))}
          style={({ pressed }) => [styles.headerButton, pressed && styles.pressed]}
        >
          <SharedIcon
            name={tracklist.repeat === "one" ? "repeatOne" : "repeat"}
            size={20}
            color={tracklist.repeat === "off" ? colors.muted : colors.accent}
          />
        </Pressable>
        {/* Where Now playing has it, and the same: the player closes. Over the
            title, which spans the header, for it to take the touch. */}
        <View pointerEvents="box-none" style={styles.headerMiddle}>
          <PlayerClose onPress={onMinimize} />
        </View>
      </View>
      <View style={styles.body}>
      {empty ? (
        <View style={styles.empty}>
          <Text style={styles.emptyText}>The tracklist is empty.</Text>
        </View>
      ) : (
        <View
          ref={frame}
          style={styles.frame}
          onLayout={() =>
            frame.current?.measureInWindow((_x, y, _width, height) => {
              frameBox.current = { top: y, height };
            })
          }
        >
          <PositionList
            listRef={list}
            layout={layout}
            positions={positions}
            extraData={renderItem}
            renderItem={renderItem}
            keyExtractor={keyExtractor}
            onViewableItemsChanged={onViewableItemsChanged}
            bottomInset={transportHeight}
            onScroll={(y) => {
              scrollY.current = y;
              retarget();
            }}
          />
          {drag != null ? <HeldRow drag={drag} travel={travel} paused={paused} /> : null}
          {/* A slight fade under the header, as under the buttons. */}
          <View pointerEvents="none" style={styles.topFade}>
            <Fade id="tracklistTopFade" clear={1} opaque={0} />
          </View>
        </View>
      )}
      {/* The player's buttons, where Now playing has them: the tracklist button goes back. */}
      {player != null && player.trackId != null ? (
        <View
          pointerEvents="box-none"
          style={styles.transport}
          onLayout={(event) => setTransportHeight(event.nativeEvent.layout.height)}
        >
          <Transport player={player} onTracklist={onBack} tracklistShown onOpenPage={onOpenPage} compact={compact} />
        </View>
      ) : null}
      </View>
      <RowActions
        target={stale ? null : actions}
        onSwap={onSwap}
        onRemove={onRemove}
        onClose={() => setActions(null)}
      />
    </SafeAreaView>
  );
}

const VIEWABILITY = { minimumViewTime: 150, itemVisiblePercentThreshold: 50 };

/**
 * The list itself. Uses FlatList (normal flex flow) with O(1) `getItemLayout`
 * so collapsing a single removed row's height smoothly shifts every row below
 * via Yoga without per-row `translateY` resets.
 */
function PositionList({
  listRef,
  layout,
  positions,
  extraData,
  renderItem,
  keyExtractor,
  onViewableItemsChanged,
  bottomInset,
  onScroll,
}: {
  listRef: React.RefObject<FlatList<number> | null>;
  layout: Layout;
  positions: number[];
  extraData: unknown;
  renderItem: (info: { item: number }) => React.ReactElement;
  keyExtractor: (position: number) => string;
  onViewableItemsChanged: (info: {
    viewableItems: { index?: number | null }[];
  }) => void;
  /** The height of the buttons over the list's bottom: its last row scrolls above them. */
  bottomInset: number;
  onScroll: (y: number) => void;
}) {
  const [initialIndex] = useState(() =>
    Math.max(0, Math.min(startPosition(layout), positions.length - 1)),
  );
  const getItemLayout = useCallback(
    (_data: ArrayLike<number> | null | undefined, index: number) => {
      if (index < 0 || index >= layout.count) {
        const clamped = Math.max(0, Math.min(index, layout.count));
        return { length: ROW_HEIGHT, offset: offsetOf(layout, clamped), index };
      }
      const item = itemAt(layout, index);
      return {
        length: item.kind === "header" ? HEADER_HEIGHT : ROW_HEIGHT,
        offset: offsetOf(layout, index),
        index,
      };
    },
    [layout],
  );
  return (
    <FlatList<number>
      ref={listRef}
      data={positions}
      extraData={extraData}
      renderItem={renderItem}
      keyExtractor={keyExtractor}
      getItemLayout={getItemLayout}
      initialScrollIndex={initialIndex}
      initialNumToRender={INITIAL_ROWS}
      maxToRenderPerBatch={BATCH_ROWS}
      windowSize={WINDOW_SIZE}
      onViewableItemsChanged={onViewableItemsChanged}
      viewabilityConfig={VIEWABILITY}
      contentContainerStyle={{ paddingBottom: bottomInset }}
      onScroll={(event) => onScroll(event.nativeEvent.contentOffset.y)}
      scrollEventThrottle={16}
    />
  );
}

/**
 * Smoothly shrinks a single removed slot's height to 0 on the UI thread so
 * FlatList's flex layout pulls every row below up in lockstep. Snaps back to
 * full height immediately if `collapsed` resets (timeout or reused duplicate key).
 */
function CollapsibleSlot({
  height: fullHeight,
  collapsed,
  children,
}: {
  height: number;
  collapsed: boolean;
  children: React.ReactNode;
}) {
  const styles = useStyles();
  const progress = useSharedValue(1);
  useLayoutEffect(() => {
    if (collapsed) {
      progress.set(withTiming(0, { duration: REMOVE_COLLAPSE_MS, easing: REMOVE_EASING }));
    } else if (progress.get() !== 1) {
      cancelAnimation(progress);
      progress.set(1);
    }
  }, [collapsed, progress]);
  const animStyle = useAnimatedStyle(() => {
    const p = progress.get();
    return { height: fullHeight * p, opacity: p };
  }, [fullHeight]);
  return (
    <Animated.View
      pointerEvents={collapsed ? "none" : "auto"}
      style={[styles.collapsible, animStyle]}
    >
      {children}
    </Animated.View>
  );
}

function SectionHeader({
  segment,
  collapsing,
}: {
  segment: Segment;
  collapsing: boolean;
}) {
  const styles = useStyles();
  const clear =
    segment.role === "queue"
      ? { label: "Clear queue", run: () => tapeMobileClient.clearQueue() }
      : segment.role === "next"
        ? { label: "Clear", run: () => tapeMobileClient.clearTracklist() }
        : null;
  return (
    <CollapsibleSlot height={HEADER_HEIGHT} collapsed={collapsing}>
      <View style={styles.sectionHeader}>
        <Text accessibilityRole="header" style={styles.sectionTitle}>
          {segment.label}
          {segment.role !== "current" && (
            <Text style={styles.sectionCount}>{`  ${segment.count}`}</Text>
          )}
        </Text>
        {clear && (
          <Pressable
            accessibilityRole="button"
            accessibilityLabel={
              segment.role === "next" ? "Clear Next up and Queue" : clear.label
            }
            hitSlop={8}
            onPress={() => act(clear.run)}
            style={({ pressed }) => pressed && styles.pressed}
          >
            <Text style={styles.link}>{clear.label}</Text>
          </Pressable>
        )}
      </View>
    </CollapsibleSlot>
  );
}

const PlaceholderRow = React.memo(function PlaceholderRow({ position }: { position: number }) {
  const styles = useStyles();
  return (
    <View style={styles.row}>
      <View style={styles.grip} />
      <View style={styles.rowBody}>
        <View style={styles.artwork} />
        <View style={styles.info}>
          <View style={[styles.skeleton, { width: `${45 + ((position * 37) % 35)}%` }]} />
          <View style={[styles.skeleton, styles.skeletonShort]} />
        </View>
      </View>
    </View>
  );
});

const TracklistRow = React.memo(
  function TracklistRow({
    entry,
    role,
    up,
    down,
    paused,
    slot,
    collapsing,
    gap,
    drag,
    onPlay,
    onActions,
    onSwap,
    onRemove,
  }: {
    entry: TracklistEntryDto;
    role: Role;
    up: number | null;
    down: number | null;
    paused: boolean;
    /** The tape position the row stands at; it shows another entry while a held row passes. */
    slot: number;
    /** True while this row's height is collapsing to 0 after removal. */
    collapsing: boolean;
    /** The held row would be dropped here: the row is an empty place. */
    gap: boolean;
    /** The grip's drag, for a row that can move. */
    drag: DragControl | null;
    onPlay: (position: number, id: string) => void;
    onActions: (target: Omit<Actions, "version">, id: string) => void;
    onSwap: (first: number, second: number, id: string) => void;
    onRemove: (position: number, id: string) => void;
  }) {
    const styles = useStyles();
    const current = role === "current";
    const here = entry.file === "local";
    // The actions of the long-press sheet, for assistive technology.
    const accessibilityActions = [
      ...(up != null ? [{ name: "moveUp", label: "Move up" }] : []),
      ...(down != null ? [{ name: "moveDown", label: "Move down" }] : []),
      ...(!current ? [{ name: "remove", label: "Remove from tracklist" }] : []),
    ];
    return (
      <CollapsibleSlot height={ROW_HEIGHT} collapsed={collapsing}>
        {/* A swipe to the left removes the row; the one playing stays. */}
        <SwipeRow
          onRemove={current || gap ? undefined : () => onRemove(entry.position, entry.id)}
          resetKey={`${entry.position}:${entry.id}`}
          list={SWIPE_LIST}
        >
          <View style={[styles.row, current && styles.rowCurrent]}>
            {gap ? <View style={styles.gap} /> : null}
            {/* Kept while the row is a gap: the finger that holds a row holds this
                grip. A row that cannot move keeps its place, for the artwork to line up. */}
            {drag ? <Grip slot={slot} drag={drag} hidden={gap} /> : <View style={styles.grip} />}
            <Pressable
              accessibilityRole="button"
              accessibilityState={{ selected: current }}
              accessibilityActions={accessibilityActions}
              onAccessibilityAction={(event) => {
                switch (event.nativeEvent.actionName) {
                  case "moveUp":
                    if (up != null) onSwap(entry.position, up, entry.id);
                    return;
                  case "moveDown":
                    if (down != null) onSwap(entry.position, down, entry.id);
                    return;
                  case "remove":
                    onRemove(entry.position, entry.id);
                    return;
                }
              }}
              accessibilityLabel={[
                entry.title,
                entry.artist,
                here ? null : "Not on this phone",
                current ? "Playing now" : null,
              ]
                .filter(Boolean)
                .join(", ")}
              accessibilityHint={current ? "Starts it over" : "Plays it. Long press for more actions"}
              disabled={gap || collapsing}
              onPress={() => onPlay(entry.position, entry.id)}
              onLongPress={
                current || collapsing
                  ? undefined
                  : () =>
                      onActions(
                        {
                          position: entry.position,
                          up,
                          down,
                          title: entry.title,
                        },
                        entry.id,
                      )
              }
              style={[styles.rowBody, gap && styles.hidden]}
            >
              <RowBody entry={entry} role={role} paused={paused} />
            </Pressable>
          </View>
        </SwipeRow>
      </CollapsibleSlot>
    );
  },
  (prev, next) =>
    prev.role === next.role &&
    prev.up === next.up &&
    prev.down === next.down &&
    prev.paused === next.paused &&
    prev.slot === next.slot &&
    prev.collapsing === next.collapsing &&
    prev.gap === next.gap &&
    prev.drag === next.drag &&
    prev.onPlay === next.onPlay &&
    prev.onActions === next.onActions &&
    prev.onSwap === next.onSwap &&
    prev.onRemove === next.onRemove &&
    prev.entry.id === next.entry.id &&
    prev.entry.title === next.entry.title &&
    prev.entry.artist === next.entry.artist &&
    sameArtwork(prev.entry.artwork, next.entry.artwork) &&
    prev.entry.durationMs === next.entry.durationMs &&
    prev.entry.file === next.entry.file &&
    prev.entry.position === next.entry.position,
);

/** A row's artwork, title, artist and duration. */
function RowBody({ entry, role, paused }: { entry: TracklistEntryDto; role: Role; paused: boolean }) {
  const colors = useColors();
  const styles = useStyles();
  const current = role === "current";
  const here = entry.file === "local";
  const uri = artworkUri(entry.artwork, ROW_ARTWORK_SIZE);
  const source = useMemo(() => (uri ? { uri } : null), [uri]);
  return (
    <>
      <View style={[styles.artwork, !here && styles.dimmed]}>
        {source ? (
          <Image
            source={source}
            cachePolicy="memory-disk"
            contentFit="cover"
            transition={0}
            style={styles.artworkImage}
          />
        ) : (
          <View accessible={false} style={styles.artworkImage}>
            <SharedIcon name="waveform" size={16} color={colors.faint} />
          </View>
        )}
        {current && (
          <View style={styles.artworkOverlay}>
            <SharedIcon name={paused ? "pause" : "playing"} size={16} color={colors.accent} />
          </View>
        )}
      </View>
      <View style={[styles.info, !here && styles.dimmed]}>
        <Text
          numberOfLines={1}
          style={[styles.title, role === "history" && styles.historyText, current && styles.currentText]}
        >
          {entry.title}
        </Text>
        <Text numberOfLines={1} style={styles.artist}>
          {entry.artist}
        </Text>
      </View>
      <Text style={[styles.duration, !here && styles.dimmed]}>
        {entry.durationMs != null ? formatTime(entry.durationMs) : ""}
      </Text>
    </>
  );
}

/**
 * The grip at the start of a row that can move: its dots say the row can be
 * dragged, and a drag that starts on it takes the row.
 */
function Grip({ slot, drag, hidden }: { slot: number; drag: DragControl; hidden: boolean }) {
  const styles = useStyles();
  const { owner, travel, step, start, move, end } = drag;
  const gesture = usePanGesture({
    minDistance: 0,
    onActivate: (event) => {
      "worklet";
      if (owner.get() !== -1) return;
      owner.set(slot);
      travel.set(0);
      step.set(0);
      // The grip spans the row's height: the row's top is the finger's, less
      // where the finger is in the grip.
      scheduleOnRN(start, slot, event.absoluteY - event.y);
    },
    onUpdate: (event) => {
      "worklet";
      if (owner.get() !== slot) return;
      travel.set(event.translationY);
      const reached = Math.round(event.translationY / DRAG_STEP);
      if (reached !== step.get()) {
        step.set(reached);
        scheduleOnRN(move, reached * DRAG_STEP);
      }
    },
    onDeactivate: (event) => {
      "worklet";
      if (owner.get() !== slot) return;
      owner.set(-1);
      scheduleOnRN(end, event.canceled, event.translationY);
    },
  });
  return (
    <GestureDetector gesture={gesture}>
      <View accessible={false} style={[styles.grip, hidden && styles.hidden]}>
        <GripDots />
      </View>
    </GestureDetector>
  );
}

/** Two columns of three square dots, as IBM Plex draws its dots. */
function GripDots({ strong = false }: { strong?: boolean }) {
  const styles = useStyles();
  return (
    <View style={styles.dots}>
      {[0, 1, 2, 3, 4, 5].map((dot) => (
        <View key={dot} style={[styles.dot, strong && styles.dotStrong]} />
      ))}
    </View>
  );
}

/** The held row, lifted over the list, under the finger. */
function HeldRow({ drag, travel, paused }: { drag: Drag; travel: SharedValue<number>; paused: boolean }) {
  const styles = useStyles();
  const follow = useAnimatedStyle(() => ({ transform: [{ translateY: travel.get() }] }));
  return (
    <Animated.View pointerEvents="none" style={[styles.held, { top: drag.top }, follow]}>
      <View style={styles.grip}>
        <GripDots strong />
      </View>
      <View style={styles.rowBody}>
        <RowBody entry={drag.entry} role={drag.role} paused={paused} />
      </View>
    </Animated.View>
  );
}

/** How far the track playing is, along the top edge of the buttons under the list. */
/** The actions of a long-pressed row, in a sheet. */
function RowActions({
  target,
  onSwap,
  onRemove,
  onClose,
}: {
  target: Actions | null;
  onSwap: (version: TracklistVersion, first: number, second: number) => void;
  onRemove: (version: TracklistVersion, position: number) => void;
  onClose: () => void;
}) {
  const styles = useStyles();
  const insets = useSafeAreaInsets();
  const move = (to: "up" | "down") => {
    if (target == null) return;
    const neighbour = target[to];
    if (neighbour == null) return;
    onClose();
    onSwap(target.version, target.position, neighbour);
  };
  return (
    <Modal animationType="slide" transparent visible={target != null} onRequestClose={onClose}>
      <Pressable
        accessibilityRole="button"
        accessibilityLabel="Close actions"
        style={styles.dim}
        onPress={onClose}
      />
      <View style={[styles.sheet, { paddingBottom: 16 + insets.bottom }]}>
        <View style={styles.grab} />
        <Text numberOfLines={1} style={styles.sheetTitle}>
          {target?.title}
        </Text>
        <ActionRow
          text="Move up"
          disabled={target?.up == null}
          onPress={() => move("up")}
        />
        <ActionRow
          text="Move down"
          disabled={target?.down == null}
          onPress={() => move("down")}
        />
        {target != null && (
          <ActionRow
            text="Remove from tracklist"
            danger
            onPress={() => {
              onClose();
              onRemove(target.version, target.position);
            }}
          />
        )}
      </View>
    </Modal>
  );
}

function ActionRow({
  text,
  danger = false,
  disabled = false,
  onPress,
}: {
  text: string;
  danger?: boolean;
  disabled?: boolean;
  onPress: () => void;
}) {
  const styles = useStyles();
  return (
    <Pressable
      accessibilityRole="button"
      accessibilityLabel={text}
      accessibilityState={{ disabled }}
      disabled={disabled}
      onPress={onPress}
      style={({ pressed }) => [
        styles.action,
        disabled && styles.disabled,
        pressed && styles.pressed,
      ]}
    >
      <Text style={[styles.actionText, danger && styles.danger]}>{text}</Text>
    </Pressable>
  );
}

const useStyles = makeStyles((colors) => ({
  screen: { flex: 1, backgroundColor: colors.background },
  header: {
    flexDirection: "row",
    alignItems: "center",
    // As tall as Now playing's row over the cover: the down buttons meet.
    height: PLAYER_TOP_HEIGHT,
    paddingLeft: 16,
    paddingRight: 8,
  },
  headerMiddle: {
    ...StyleSheet.absoluteFill,
    alignItems: "center",
    justifyContent: "center",
  },
  // As high as the header: a touch is not taken outside it.
  headerButton: {
    width: 44,
    height: PLAYER_TOP_HEIGHT,
    alignItems: "center",
    justifyContent: "center",
  },
  headerText: { flex: 1 },
  headerTitle: { color: colors.text, fontSize: 18, fontWeight: "700" },
  currentButton: {
    minHeight: 44,
    paddingHorizontal: 10,
    justifyContent: "center",
  },
  link: { color: colors.accent, fontSize: 14, fontWeight: "600" },
  empty: { flex: 1, alignItems: "center", justifyContent: "center", padding: 24 },
  emptyText: { color: colors.muted, fontSize: 14 },
  sectionHeader: {
    height: HEADER_HEIGHT,
    backgroundColor: colors.background,
    flexDirection: "row",
    alignItems: "flex-end",
    justifyContent: "space-between",
    paddingHorizontal: 16,
    paddingBottom: 8,
  },
  sectionTitle: { color: colors.text, fontSize: 14, fontWeight: "700" },
  sectionCount: { color: colors.muted, fontWeight: "400" },
  body: { flex: 1 },
  frame: { flex: 1 },
  transport: { position: "absolute", left: 0, right: 0, bottom: 0 },
  topFade: { position: "absolute", left: 0, right: 0, top: 0, height: 24 },
  row: {
    height: ROW_HEIGHT,
    flexDirection: "row",
    alignItems: "center",
  },
  rowBody: {
    flex: 1,
    height: ROW_HEIGHT,
    flexDirection: "row",
    alignItems: "center",
    paddingRight: 16,
  },
  rowCurrent: { backgroundColor: colors.accentTint },
  gap: {
    ...StyleSheet.absoluteFill,
    marginHorizontal: 12,
    marginVertical: 4,
    borderRadius: 8,
    borderWidth: 1.5,
    borderStyle: "dashed",
    borderColor: colors.accent,
  },
  hidden: { opacity: 0 },
  grip: {
    width: GRIP_WIDTH,
    height: ROW_HEIGHT,
    alignItems: "center",
    justifyContent: "center",
  },
  dots: { width: 8, flexDirection: "row", flexWrap: "wrap", gap: 2 },
  dot: { width: 3, height: 3, backgroundColor: colors.faint },
  dotStrong: { backgroundColor: colors.text },
  collapsible: { overflow: "hidden" },
  held: {
    position: "absolute",
    left: 0,
    right: 0,
    height: ROW_HEIGHT,
    flexDirection: "row",
    alignItems: "center",
    borderRadius: 8,
    backgroundColor: colors.raised,
    shadowColor: "#000",
    shadowOpacity: 0.35,
    shadowRadius: 12,
    shadowOffset: { width: 0, height: 8 },
    elevation: 8,
  },
  artwork: {
    width: ROW_ARTWORK_SIZE,
    height: ROW_ARTWORK_SIZE,
    borderRadius: 6,
    overflow: "hidden",
    backgroundColor: colors.surface,
  },
  artworkImage: {
    width: "100%",
    height: "100%",
    alignItems: "center",
    justifyContent: "center",
  },
  artworkOverlay: {
    ...StyleSheet.absoluteFill,
    alignItems: "center",
    justifyContent: "center",
    backgroundColor: "rgba(0, 0, 0, 0.55)",
  },
  info: { flex: 1, minWidth: 0, marginLeft: 12, justifyContent: "center" },
  title: { color: colors.text, fontSize: 15, fontWeight: "500" },
  historyText: { color: colors.secondary },
  currentText: { color: colors.accent },
  artist: { color: colors.muted, fontSize: 12, marginTop: 2 },
  duration: {
    color: colors.muted,
    fontSize: 12,
    marginLeft: 12,
    fontFamily: fonts.mono,
    fontVariant: ["tabular-nums"],
  },
  dimmed: { opacity: 0.45 },
  skeleton: { height: 10, borderRadius: 5, backgroundColor: colors.surface },
  skeletonShort: { width: "30%", marginTop: 8 },
  dim: { flex: 1, backgroundColor: colors.scrim },
  sheet: {
    backgroundColor: colors.surface,
    borderTopLeftRadius: 16,
    borderTopRightRadius: 16,
    paddingHorizontal: 16,
    paddingTop: 8,
  },
  grab: {
    alignSelf: "center",
    backgroundColor: colors.faint,
    borderRadius: 2,
    height: 4,
    marginBottom: 10,
    width: 34,
  },
  sheetTitle: {
    color: colors.text,
    fontSize: 16,
    fontWeight: "700",
    marginBottom: 6,
  },
  action: {
    justifyContent: "center",
    borderTopColor: colors.line,
    borderTopWidth: StyleSheet.hairlineWidth,
    minHeight: 48,
  },
  danger: { color: colors.error },
  actionText: { color: colors.text, fontSize: 15 },
  disabled: { opacity: 0.35 },
  pressed: { opacity: 0.65 },
}));

/** Hidden, the list draws only what stays this long, for a skip to stay quick. */
const SETTLE_MS = 800;

// Hidden, the list draws neither the player nor each change of the tracklist.
const HeldTracklist = React.memo(
  Tracklist,
  (previous, next) =>
    !previous.shown &&
    !next.shown &&
    previous.compact === next.compact &&
    previous.tracklist === next.tracklist,
);

/**
 * Hidden, the list catches up once skips settle, in the background: it is
 * drawn, on the current entry, when it opens. Shown, it follows every change.
 */
export default function SettledTracklist(props: React.ComponentProps<typeof Tracklist>) {
  const { shown, tracklist } = props;
  const [settled, setSettled] = useState(tracklist);
  if (shown && settled !== tracklist) setSettled(tracklist);
  useEffect(() => {
    if (shown || settled === tracklist) return;
    const timer = setTimeout(() => startTransition(() => setSettled(tracklist)), SETTLE_MS);
    return () => clearTimeout(timer);
  }, [shown, tracklist, settled]);
  return <HeldTracklist {...props} tracklist={shown ? tracklist : settled} />;
}
