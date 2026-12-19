import { useRemote, useRemoteName } from "@/src/tape/useTarget";
import React, {
  startTransition,
  useCallback,
  useEffect,
  useLayoutEffect,
  useMemo,
  useRef,
  useState,
} from "react";
import {
  Pressable,
  StyleSheet,
  View,
  VirtualizedList,
  type GestureResponderEvent,
} from "react-native";
import * as Haptics from "expo-haptics";
import { Image } from "expo-image";
import { Text } from "./Text";
import {
  GestureDetector,
  GestureStateManager,
  ScrollView as GHScrollView,
  usePanGesture,
  type PanGesture,
} from "react-native-gesture-handler";
import Animated, {
  Easing,
  cancelAnimation,
  useAnimatedStyle,
  useSharedValue,
  withTiming,
  type SharedValue,
} from "react-native-reanimated";
import { SafeAreaView } from "react-native-safe-area-context";
import { scheduleOnRN } from "react-native-worklets";

import type { RepeatDto, TracklistVersion } from "tape-mobile-bridge";
import { act } from "@/src/components/Downloads";
import { tapeMobileClient } from "@/src/tape/client";
import { formatTime } from "@/src/tape/format";
import type { PlayerDto, TracklistDto, TracklistEntryDto } from "@/src/tape/types";
import { artworkUri, sameArtwork } from "@/src/tape/artwork";
import type { OpenPage } from "@/src/navigation/routes";
import { CatalogMenu, menuAt, trackSubject, type MenuTarget, type TracklistMenu } from "./CatalogMenu";
import {
  HEADER_HEIGHT,
  ROW_HEIGHT,
  dropTarget,
  indexOf,
  itemAt,
  layoutOf,
  moved,
  offsetOf,
  positionAtY,
  rowAt,
  sameMove,
  sourceOf,
  staying,
  stepMove,
  type Layout,
  type Move,
  type Role,
  type Segment,
} from "./tracklistLayout";
import PlayerClose, { PLAYER_TOP_HEIGHT } from "./PlayerClose";
import Fade from "./Fade";
import SharedIcon from "./SharedIcon";
import SwipeRow, { REMOVE_WAIT_MS, closeSwipedRow, restoreRemovedRow } from "./SwipeRow";
import Transport from "./Transport";
import { fonts, makeStyles, useColors } from "./theme";

/** A row's cover, in dp. */
export const ROW_ARTWORK_SIZE = 40;
/** The repeat modes, as the button reads them out, and the one a tap turns to. */
const REPEAT_LABELS: Record<RepeatDto, string> = { off: "Repeat off", all: "Repeat all", one: "Repeat one" };
const NEXT_REPEAT: Record<RepeatDto, RepeatDto> = { off: "all", all: "one", one: "off" };
/** Rows the core sends on each side of the current track (explicit pages return `PAGE_ROWS * 2`). */
const PAGE_ROWS = 50;
/** Trailing rows kept behind the scroll direction when prefetching a new page. */
const LEAD_ROWS = 15;
/** How far ahead of the viewport to prefetch the next page from the core. */
const PREFETCH_ROWS = 35;
/** Quantize explicit page starts so fast scrolling sends at most one request per stride. */
const PAGE_STEP = 25;
/** Upper bound on cached rows kept in JS memory across pages of one tracklist version. */
const MAX_CACHED_ENTRIES = 300;
/** VirtualizedList parameters (initial batch, incremental batch, window in viewports). */
const INITIAL_ROWS = 20;
const BATCH_ROWS = 20;
const WINDOW_SIZE = 7;
/** The name the rows' swipes go by: put away, the list closes only its own. */
const SWIPE_LIST = "tracklist";
/** The width of a row's grip, which drags it, at its start. */
const GRIP_WIDTH = 40;
/** Limits the grip pan gesture to the leading grip column so row-body touches go straight to the list. */
const GRIP_HIT_SLOP = { left: 0, width: GRIP_WIDTH } as const;
/** The finger's travel, in px, that the drag reports to the page at a time. */
const DRAG_STEP = 8;
/** Near this distance from an edge of the list, a dragged row scrolls it. */
const SCROLL_EDGE = 56;
/** The fastest a dragged row scrolls the list, in px per frame. */
const SCROLL_SPEED = 12;
const FRAME_MS = 16;
/** How long a dropped row shows in its new place without the core's answer. */
const MOVE_WAIT_MS = 3000;
/** Duration of the smooth height collapse closing a removed track's gap. */
const REMOVE_COLLAPSE_MS = 240;
const REMOVE_EASING = Easing.out(Easing.cubic);
/** Put away, the list goes back to the current entry once it has faded out. */
const HIDDEN_SCROLL_MS = 300;

/** A move sent at `version`, shown until the core's next version answers it. */
type Dropped = Move & { version: TracklistVersion };

/**
 * A row held by its grip: the list shows it moved to `target`, an empty
 * place, until the drop. The move is sent at the version the drag started
 * on: a tracklist that changed meanwhile drops it.
 */
type Drag = {
  target: Move;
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
 * What the gesture's thread needs to know whether a touch takes a row by
 * its grip: the list as drawn, the rows loaded, and whether a row can be
 * taken at all.
 */
type Grab = { layout: Layout; first: number; end: number; enabled: boolean };

/**
 * The row whose grip is at `(x, y)` in the list's frame, scrolled to
 * `scroll`, if it can be taken: its tape position and its top in the list's content.
 */
function gripAt(grab: Grab, x: number, y: number, scroll: number) {
  "worklet";
  if (!grab.enabled || x < 0 || x >= GRIP_WIDTH) return null;
  const row = rowAt(grab.layout, y + scroll);
  if (row == null || row.role === "current" || row.position < grab.first || row.position >= grab.end) {
    return null;
  }
  return { position: row.position, contentTop: row.top };
}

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
  const top = held.middle - ROW_HEIGHT / 2 + held.travel + scrollY - held.scrollStart;
  return dropTarget(layout, held.target.from, top) ?? held.target;
}

/**
 * A row goes by the entry it shows, also while a held or dropped row's move
 * shows entries in other places: once the core makes the move, or removes
 * an entry, each keeps its view and its decoded artwork. A header goes by
 * its section.
 */
function itemKey(
  entries: ReadonlyMap<number, TracklistEntryDto>,
  layout: Layout,
  step: Move | null,
  listIndex: number,
) {
  const item = itemAt(layout, listIndex);
  if (item.kind === "header") return `header-${item.segment.role}`;
  const source = sourceOf(step, item.position);
  const entry = entries.get(source);
  return entry != null ? `entry-${entry.entry}` : `tape-${source}`;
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

/** The entry at a tape position, or null while its page is not loaded. */
export function entryAt(tracklist: TracklistDto, position: number) {
  return position >= tracklist.visibleStart && position < tracklist.visibleEnd
    ? tracklist.rows[position - tracklist.visibleStart]
    : null;
}

/** Whether `entry` is still at `position`: what a row showed, when it acts. */
function stillAt(entries: ReadonlyMap<number, TracklistEntryDto>, position: number, entry: string) {
  return entries.get(position)?.entry === entry;
}

/** Merges a tracklist page's rows into a bounded LRU cache for the current version. */
function mergeEntries(
  previous: { version: TracklistVersion; rows: ReadonlyMap<number, TracklistEntryDto> } | null,
  tracklist: TracklistDto,
) {
  const rows =
    previous != null && previous.version === tracklist.version
      ? new Map(previous.rows)
      : new Map<number, TracklistEntryDto>();
  for (const row of tracklist.rows) {
    rows.delete(row.position);
    rows.set(row.position, row);
  }
  if (rows.size > MAX_CACHED_ENTRIES) {
    for (const position of rows.keys()) {
      rows.delete(position);
      if (rows.size <= MAX_CACHED_ENTRIES) break;
    }
  }
  return rows;
}

/** Whether the tape page is the one that follows the current track. */
function following(tracklist: TracklistDto) {
  const head = tracklist.head ?? 0;
  return (
    tracklist.visibleStart === Math.max(0, head - PAGE_ROWS) &&
    tracklist.visibleEnd === Math.min(tracklist.totalCount, head + PAGE_ROWS + 1)
  );
}

/** The menu of a long-pressed row: the entry it was opened on. */
type RowMenu = { target: MenuTarget; position: number; entry: string; current: boolean };

/**
 * The Tracklist page: what was played, what plays and what is to come, and
 * the player's buttons under it. A row's grip moves it anywhere but onto the
 * current entry: into History, the Queue or Next up. A long
 * press opens the track's menu.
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
  const layout = useMemo(
    () => layoutOf(shownTracklist.totalCount, shownTracklist.head, shownTracklist.queueLen),
    [shownTracklist.totalCount, shownTracklist.head, shownTracklist.queueLen],
  );
  // Keep every page fetched for the current tracklist version so scrolling back
  // never reverts rows to placeholders or forces unmount/remount churn.
  const [entryCache, setEntryCache] = useState<{
    version: TracklistVersion;
    source: TracklistDto;
    rows: ReadonlyMap<number, TracklistEntryDto>;
  }>(() => ({
    version: shownTracklist.version,
    source: shownTracklist,
    rows: mergeEntries(null, shownTracklist),
  }));
  const entries =
    entryCache.source === shownTracklist
      ? entryCache.rows
      : mergeEntries(entryCache, shownTracklist);
  if (entryCache.source !== shownTracklist) {
    setEntryCache({ version: shownTracklist.version, source: shownTracklist, rows: entries });
  }
  const list = useRef<InstanceType<typeof VirtualizedList>>(null);
  const [rowMenu, setRowMenu] = useState<RowMenu | null>(null);
  const paused = player?.status !== "playing";

  // The list covers the whole tracklist; the core loads a page of it around
  // what is on screen.
  const latest = useRef({
    tracklist,
    shownTracklist,
    entries,
    layout,
    drawn: layout,
    landing: false,
    shown,
    viewHeight: 0,
  });

  // The page follows the current track while the page is open and after.
  useEffect(() => {
    act(() => tapeMobileClient.readTracklistPage(null));
    return () => {
      tapeMobileClient.readTracklistPage(null).catch(() => {});
    };
  }, []);
  const requested = useRef<string | null>(null);
  const { visibleStart, visibleEnd } = tracklist;
  useEffect(() => {
    // A page arrived (or the window moved): ask again if still needed.
    requested.current = null;
  }, [visibleStart, visibleEnd]);
  const [away, setAway] = useState(false);
  const awayRef = useRef(false);
  const scrollY = useRef(offsetOf(layout, startPosition(layout)));
  const syncAway = useCallback(() => {
    const { drawn: l, viewHeight: h } = latest.current;
    const seg = currentSegment(l);
    const y = scrollY.current;
    const next =
      seg != null &&
      h > 0 &&
      (offsetOf(l, seg.start + seg.count + 1) < y || offsetOf(l, seg.start) > y + h);
    if (next !== awayRef.current) {
      awayRef.current = next;
      setAway(next);
    }
  }, []);
  const ensurePages = useCallback((direction = 0) => {
    const {
      tracklist: t,
      shownTracklist: st,
      entries: map,
      drawn: l,
      shown: isShown,
      viewHeight: h,
    } = latest.current;
    // Unseen or unmeasured, the list asks for nothing: the page follows the current track.
    if (!isShown || h <= 0 || t.totalCount === 0 || st.version !== t.version) return;
    const y = scrollY.current;
    const firstPos = positionAtY(l, Math.max(0, y));
    const lastPos = positionAtY(l, Math.max(0, y + h));
    const wantStart = Math.max(0, firstPos - PREFETCH_ROWS);
    const wantEnd = Math.min(t.totalCount - 1, lastPos + PREFETCH_ROWS);
    let missingPos = -1;
    for (let pos = wantStart; pos <= wantEnd; pos += 1) {
      if (!map.has(pos)) {
        missingPos = pos;
        break;
      }
    }
    if (missingPos < 0) return;
    const head = t.head ?? 0;
    const headStart = Math.max(0, head - PAGE_ROWS);
    const headEnd = Math.min(t.totalCount - 1, head + PAGE_ROWS);
    const pageSpan = PAGE_ROWS * 2;
    let start: number | null;
    if (wantStart >= headStart && wantEnd <= headEnd) {
      start = null;
    } else {
      let raw: number;
      if (direction > 0) {
        raw = Math.floor(Math.max(0, firstPos - LEAD_ROWS) / PAGE_STEP) * PAGE_STEP;
      } else if (direction < 0) {
        raw =
          Math.ceil(Math.max(0, lastPos + 1 - pageSpan + LEAD_ROWS) / PAGE_STEP) * PAGE_STEP;
      } else {
        raw =
          Math.floor(Math.max(0, Math.floor((firstPos + lastPos) / 2) - PAGE_ROWS) / PAGE_STEP) *
          PAGE_STEP;
      }
      if (missingPos < raw) {
        raw = Math.floor(missingPos / PAGE_STEP) * PAGE_STEP;
      } else if (missingPos >= raw + pageSpan) {
        raw = Math.floor(Math.max(0, missingPos - PAGE_ROWS) / PAGE_STEP) * PAGE_STEP;
      }
      start = Math.max(0, raw);
    }
    const key = String(start);
    if (requested.current === key) return;
    requested.current = key;
    act(() => tapeMobileClient.readTracklistPage(start));
  }, []);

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
  // A row dragged by its grip. The state draws it; the ref is what the
  // gesture's callbacks and the scrolling read between renders.
  const [drag, setDrag] = useState<Drag | null>(null);
  const dragging = useRef<Drag | null>(null);
  // A tracklist that changes under the held row (a track ends, say), or the
  // page put away, lets go of it: the finger's drop does nothing.
  const liveDrag = drag != null && drag.version === shownTracklist.version && shown ? drag : null;
  const onPlay = useCallback((position: number, entry: string) => {
    // A tap on another row closes the one open on its buttons; one while a
    // row is held is another finger's.
    if (closeSwipedRow(SWIPE_LIST) || dragging.current != null) return;
    const { tracklist: t, entries: map } = latest.current;
    if (!stillAt(map, position, entry)) return;
    act(() => tapeMobileClient.activateTracklistEntry(t.version, position, true));
  }, []);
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
  const onRowMove = useCallback((step: Move, entry: string) => {
    const { tracklist: t, entries: map } = latest.current;
    if (!stillAt(map, step.from, entry)) return;
    act(() => tapeMobileClient.moveTracklistEntry(t.version, step.from, step.to, step.queued));
  }, []);
  const onRowRemove = useCallback(
    (position: number, entry: string) => {
      const { shownTracklist: t, entries: map } = latest.current;
      if (stillAt(map, position, entry)) startRemoval(t.version, position);
    },
    [startRemoval],
  );
  const onMenu = useCallback(
    (entry: TracklistEntryDto, current: boolean, event: GestureResponderEvent) => {
      const { entries: map } = latest.current;
      if (!stillAt(map, entry.position, entry.entry)) return;
      setRowMenu({ target: menuAt(trackSubject(entry), event), position: entry.position, entry: entry.entry, current });
    },
    [],
  );
  // Removing checks the entry is still where the menu was opened.
  const tracklistMenu = useMemo<TracklistMenu>(
    () => ({
      onRemove:
        rowMenu == null || rowMenu.current ? null : () => onRowRemove(rowMenu.position, rowMenu.entry),
    }),
    [rowMenu, onRowRemove],
  );

  // The list's frame, and how much of it the player's buttons leave in view:
  // they lie over its bottom, which scrolls out from under them.
  const [frameHeight, setFrameHeight] = useState(0);
  const [transportHeight, setTransportHeight] = useState(0);
  const transportShown = player != null && player.trackId != null;
  const remote = useRemote();
  const remoteName = useRemoteName();
  const remoteAvailable = useMemo(
    () => (remote?.device == null ? null : new Set(remote.available)),
    [remote],
  );
  const disconnected = remote?.device != null && !remote.connected;
  const bottomInset = transportHeight;
  const viewHeight = Math.max(0, frameHeight - bottomInset);
  // What is in view, for the gesture's thread and the scrolling to read.
  const shownHeight = useSharedValue(0);
  useEffect(() => {
    shownHeight.set(viewHeight);
  }, [shownHeight, viewHeight]);
  const updateDrag = useCallback((next: Drag | null) => {
    dragging.current = next;
    setDrag(next);
  }, []);
  const travel = useSharedValue(0);
  const step = useSharedValue(0);

  const retarget = useCallback(() => {
    const held = dragging.current;
    if (held == null) return;
    const target = heldTarget(latest.current.layout, held, scrollY.current);
    if (!sameMove(target, held.target)) {
      void Haptics.selectionAsync().catch(() => {});
      updateDrag({ ...held, target });
    }
  }, [updateDrag]);

  const [dropped, setDropped] = useState<Dropped | null>(null);
  const control = useMemo(
    () => ({
      start: (position: number, rowTop: number, scrollAtStart: number) => {
        const { tracklist: t, entries: map, layout: l, landing } = latest.current;
        // A row dropped a moment ago still shows where the core is to put it.
        if (landing) return;
        closeSwipedRow(SWIPE_LIST);
        const entry = map.get(position) ?? null;
        const index = indexOf(l, position);
        const item = index < 0 ? null : itemAt(l, index);
        if (entry == null || item?.kind !== "row") return;
        void Haptics.impactAsync(Haptics.ImpactFeedbackStyle.Medium).catch(() => {});
        updateDrag({
          target: staying(l, position),
          version: t.version,
          entry,
          role: item.role,
          top: rowTop,
          middle: offsetOf(l, index) + ROW_HEIGHT / 2,
          scrollStart: scrollAtStart,
          travel: 0,
        });
      },
      move: (distance: number) => {
        const held = dragging.current;
        if (held == null) return;
        dragging.current = { ...held, travel: distance };
        retarget();
      },
      end: (canceled: boolean, distance: number) => {
        const held = dragging.current;
        if (held == null) return;
        updateDrag(null);
        // Dropped where the finger let go, not where it last stepped; let
        // go of, on a tracklist that changed meanwhile.
        const { tracklist: t, layout: l, shown } = latest.current;
        if (canceled || !shown || held.version !== t.version) return;
        void Haptics.impactAsync(Haptics.ImpactFeedbackStyle.Light).catch(() => {});
        const target = heldTarget(l, { ...held, travel: distance }, scrollY.current);
        if (sameMove(target, staying(l, target.from))) return;
        const { version } = held;
        setDropped({ ...target, version });
        act(() =>
          tapeMobileClient
            .moveTracklistEntry(version, target.from, target.to, target.queued)
            .catch((error: unknown) => {
              setDropped(null);
              throw error;
            }),
        );
      },
    }),
    [updateDrag, retarget],
  );

  // Near an edge of what is in view, the dragged row scrolls the list.
  const held = liveDrag != null;
  useEffect(() => {
    if (!held) return;
    const timer = setInterval(() => {
      const current = dragging.current;
      if (current != null) {
        const top = current.top + current.travel;
        const height = shownHeight.get();
        const speed =
          top < SCROLL_EDGE
            ? -SCROLL_SPEED * Math.min(1, (SCROLL_EDGE - top) / SCROLL_EDGE)
            : top + ROW_HEIGHT > height - SCROLL_EDGE
              ? SCROLL_SPEED * Math.min(1, (top + ROW_HEIGHT - height + SCROLL_EDGE) / SCROLL_EDGE)
              : 0;
        if (speed !== 0) {
          const { drawn: l } = latest.current;
          // The list's end scrolls above the buttons over it.
          const end = Math.max(0, offsetOf(l, l.count) - height);
          const offset = Math.max(0, Math.min(end, scrollY.current + speed));
          if (offset !== scrollY.current) {
            list.current?.scrollToOffset({ offset, animated: false });
            // Taken as scrolled: the list tells it a moment later.
            scrollY.current = offset;
            retarget();
          }
        }
      }
    }, FRAME_MS);
    return () => clearInterval(timer);
  }, [held, shownHeight, retarget]);

  // A dropped row shows in its place until the core's next version, which
  // has it there; a move the core refused leaves the version as it was.
  const shownDrop = dropped != null && dropped.version === tracklist.version ? dropped : null;
  useEffect(() => {
    if (dropped == null) return;
    const timer = setTimeout(() => setDropped(null), MOVE_WAIT_MS);
    return () => clearTimeout(timer);
  }, [dropped]);
  // The list as the held or dropped row's move makes it.
  const shownMove: Move | null = liveDrag != null ? liveDrag.target : shownDrop;
  const drawn = useMemo(
    () => (shownMove == null ? layout : (moved(layout, shownMove) ?? layout)),
    [layout, shownMove],
  );
  useLayoutEffect(() => {
    latest.current = {
      tracklist,
      shownTracklist,
      entries,
      layout,
      drawn,
      landing: shownDrop != null,
      shown,
      viewHeight,
    };
    removalRef.current = activeRemoval;
  });
  useEffect(() => {
    syncAway();
    ensurePages(0);
  }, [syncAway, ensurePages, tracklist, drawn, shown, viewHeight]);

  // A finger on a row's grip takes the row. The list's frame takes it, not
  // the row: the frame stays while the list redraws, scrolls and lets go of
  // the rows out of view, the held one among them.
  const grab = useSharedValue<Grab>({ layout, first: 0, end: 0, enabled: false });
  const scroll = useSharedValue(offsetOf(layout, startPosition(layout)));
  // The finger's travel that keeps the held row in view.
  const reach = useSharedValue({ low: 0, high: 0 });
  const pending = useSharedValue<{ position: number; contentTop: number } | null>(null);
  const taken = useSharedValue(false);
  const { start, move, end } = control;
  // Taken only with nothing moved in the list: it is drawn as `layout` is.
  const enabled = drag == null && shownDrop == null && activeRemoval == null;
  useLayoutEffect(() => {
    let first = shownTracklist.visibleStart;
    while (first > 0 && entries.has(first - 1)) first -= 1;
    let last = shownTracklist.visibleEnd;
    while (last < shownTracklist.totalCount && entries.has(last)) last += 1;
    grab.set({ layout, first, end: last, enabled });
  }, [grab, layout, shownTracklist, entries, enabled]);
  const grip = usePanGesture({
    hitSlop: GRIP_HIT_SLOP,
    // Let the pan activate on the first movement; FlatList requires this
    // gesture to fail first, and the lifted row only mounts once it activates
    // so a scroll can never strand a held row on screen.
    minDistance: 1,
    onBegin: (event) => {
      "worklet";
      const row = gripAt(grab.get(), event.x, event.y, scroll.get());
      if (row == null) {
        pending.set(null);
        GestureStateManager.fail(event.handlerTag);
        return;
      }
      pending.set(row);
    },
    onActivate: (event) => {
      "worklet";
      const row = pending.get();
      if (row == null || !grab.get().enabled) {
        pending.set(null);
        GestureStateManager.fail(event.handlerTag);
        return;
      }
      const scrollAtStart = scroll.get();
      const top = row.contentTop - scrollAtStart;
      reach.set({ low: -top, high: Math.max(-top, shownHeight.get() - ROW_HEIGHT - top) });
      taken.set(true);
      travel.set(0);
      step.set(0);
      scheduleOnRN(start, row.position, top, scrollAtStart);
    },
    onUpdate: (event) => {
      "worklet";
      if (!taken.get()) return;
      const { low, high } = reach.get();
      const distance = Math.max(low, Math.min(high, event.translationY));
      travel.set(distance);
      const reached = Math.round(distance / DRAG_STEP);
      if (reached !== step.get()) {
        step.set(reached);
        scheduleOnRN(move, reached * DRAG_STEP);
      }
    },
    onFinalize: (event) => {
      "worklet";
      pending.set(null);
      if (!taken.get()) return;
      taken.set(false);
      scheduleOnRN(end, event.canceled, travel.get());
    },
  });
  const empty = drawn.count === 0;
  // Shown again, it opens on the current track, as when first drawn; put
  // away, it lets go of its sheet and of a row open on its buttons, and the
  // page follows the current track again, for Now playing's covers.
  const [wasShown, setWasShown] = useState(shown);
  if (shown !== wasShown) {
    setWasShown(shown);
    if (!shown) setRowMenu(null);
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
      const targetIndex = startPosition(latest.current.layout);
      const targetOffset = offsetOf(latest.current.layout, targetIndex);
      scrollY.current = targetOffset;
      scroll.set(targetOffset);
      syncAway();
      list.current?.scrollToIndex({ index: targetIndex, animated: false });
    } else {
      closeSwipedRow(SWIPE_LIST);
    }
  }, [shown, scroll, syncAway]);
  // Hidden, it keeps on the current entry, for it to open there drawn. Put
  // away, it waits for its fade to end, not to jump under it.
  useEffect(() => {
    if (shown) return;
    const timer = setTimeout(() => {
      const targetIndex = startPosition(layout);
      const targetOffset = offsetOf(layout, targetIndex);
      scrollY.current = targetOffset;
      scroll.set(targetOffset);
      list.current?.scrollToIndex({ index: targetIndex, animated: false });
    }, HIDDEN_SCROLL_MS);
    return () => clearTimeout(timer);
  }, [shown, layout, scroll]);
  // Shown on the current entry, it follows it as tracks pass; not as a row
  // moved or removed before it shifts its place.
  const followed = useRef({ shown, away: false });
  const currentKey = entries.get(layout.cur)?.entry ?? null;
  useEffect(() => {
    const { shown: wasShown, away: wasAway } = followed.current;
    if (!wasShown || wasAway || !latest.current.shown) return;
    list.current?.scrollToIndex({ index: startPosition(latest.current.layout), animated: true });
  }, [currentKey]);
  const goToCurrent = () => {
    if (!following(tracklist)) {
      act(() => tapeMobileClient.readTracklistPage(null));
    }
    list.current?.scrollToIndex({ index: startPosition(layout), animated: true });
  };
  const renderItem = useCallback(
    ({ item: listIndex }: { item: number }) => {
      const item = itemAt(drawn, listIndex);
      if (item.kind === "header") {
        return (
          <SectionHeader
            segment={item.segment}
            collapsing={activeRemoval?.headerIndex === listIndex}
          />
        );
      }
      const entry = entries.get(sourceOf(shownMove, item.position));
      if (entry == null) return <PlaceholderRow position={listIndex} />;
      const onRemote = remoteAvailable == null ? null : remoteAvailable.has(entry.id);
      return (
        <TracklistRow
          entry={entry}
          role={item.role}
          up={shownMove == null ? stepMove(layout, item.position, -1) : null}
          down={shownMove == null ? stepMove(layout, item.position, 1) : null}
          // Only the current row shows it.
          paused={item.role === "current" && paused}
          collapsing={activeRemoval?.rowIndex === listIndex}
          // The place the held row would be dropped.
          gap={liveDrag != null && item.position === liveDrag.target.to}
          movable={item.role !== "current"}
          onRemote={onRemote}
          remoteName={remoteName}
          onPlay={onPlay}
          onMenu={onMenu}
          onMove={onRowMove}
          onRemove={onRowRemove}
        />
      );
    },
    [
      layout,
      drawn,
      entries,
      paused,
      shownMove,
      liveDrag,
      activeRemoval,
      remoteAvailable,
      remoteName,
      onPlay,
      onMenu,
      onRowMove,
      onRowRemove,
    ],
  );
  const keyExtractor = useCallback(
    (listIndex: number) => itemKey(entries, drawn, shownMove, listIndex),
    [entries, drawn, shownMove],
  );
  const onListScroll = useCallback(
    (y: number) => {
      const direction = y - scrollY.current;
      scrollY.current = y;
      scroll.set(y);
      if (dragging.current != null) retarget();
      syncAway();
      ensurePages(direction);
    },
    [scroll, retarget, syncAway, ensurePages],
  );
  useEffect(() => {
    followed.current = { shown, away };
  });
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
          disabled={disconnected}
          accessibilityState={{ disabled: disconnected, selected: tracklist.repeat !== "off" }}
          onPress={() => act(() => tapeMobileClient.setRepeat(NEXT_REPEAT[tracklist.repeat]))}
          style={({ pressed }) => [styles.headerButton, (pressed || disconnected) && styles.pressed]}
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
        <GestureDetector gesture={grip}>
        <View style={styles.frame} onLayout={(event) => setFrameHeight(event.nativeEvent.layout.height)}>
          <PositionList
            listRef={list}
            grip={grip}
            layout={drawn}
            extraData={renderItem}
            renderItem={renderItem}
            keyExtractor={keyExtractor}
            bottomInset={bottomInset}
            onScroll={onListScroll}
          />
          {liveDrag != null ? (
            <HeldRow
              drag={liveDrag}
              travel={travel}
              here={
                remoteAvailable == null
                  ? liveDrag.entry.file === "local"
                  : remoteAvailable.has(liveDrag.entry.id)
              }
            />
          ) : null}
          {/* A slight fade under the header, as under the buttons. */}
          <View pointerEvents="none" style={styles.topFade}>
            <Fade id="tracklistTopFade" clear={1} opaque={0} />
          </View>
        </View>
        </GestureDetector>
      )}
      {/* The player's buttons, where Now playing has them: the tracklist button goes back. */}
      <View
        collapsable={false}
        style={styles.transport}
        onLayout={(event) => setTransportHeight(event.nativeEvent.layout.height)}
      >
        <Transport player={transportShown ? player : null} onTracklist={onBack} tracklistShown onOpenPage={onOpenPage} compact={compact} />
      </View>
      </View>
      <CatalogMenu
        target={rowMenu?.target ?? null}
        tracklist={tracklistMenu}
        onOpen={onOpenPage}
        onClose={() => setRowMenu(null)}
      />
    </SafeAreaView>
  );
}

const getVirtualItem = (_data: Layout, index: number) => index;
const getVirtualItemCount = (data: Layout) => data.count;

/**
 * The list itself. Uses VirtualizedList (normal flex flow, no O(N) index array)
 * with O(1) `getItemLayout` so collapsing a single removed row's height smoothly
 * shifts every row below via Yoga without per-row `translateY` resets.
 */
function PositionList({
  listRef,
  grip,
  layout,
  extraData,
  renderItem,
  keyExtractor,
  bottomInset,
  onScroll,
}: {
  listRef: React.RefObject<InstanceType<typeof VirtualizedList> | null>;
  grip: PanGesture;
  layout: Layout;
  extraData: unknown;
  renderItem: (info: { item: number }) => React.ReactElement;
  keyExtractor: (position: number) => string;
  /** The height of the buttons over the list's bottom: its last row scrolls above them. */
  bottomInset: number;
  onScroll: (y: number) => void;
}) {
  const [initialIndex] = useState(() =>
    Math.max(0, Math.min(startPosition(layout), layout.count - 1)),
  );
  const getItemLayout = useCallback(
    (_data: Layout | null | undefined, index: number) => {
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
  const contentContainerStyle = useMemo(
    () => ({ paddingBottom: bottomInset }),
    [bottomInset],
  );
  const handleScroll = useCallback(
    (event: { nativeEvent: { contentOffset: { y: number } } }) =>
      onScroll(event.nativeEvent.contentOffset.y),
    [onScroll],
  );
  const renderScrollComponent = useCallback(
    (scrollProps: React.ComponentProps<typeof GHScrollView>) => (
      <GHScrollView {...scrollProps} requireToFail={grip} />
    ),
    [grip],
  );
  return (
    <VirtualizedList
      ref={listRef}
      data={layout}
      getItem={getVirtualItem}
      getItemCount={getVirtualItemCount}
      extraData={extraData}
      renderItem={renderItem}
      keyExtractor={keyExtractor}
      getItemLayout={getItemLayout}
      renderScrollComponent={renderScrollComponent}
      initialScrollIndex={initialIndex}
      initialNumToRender={INITIAL_ROWS}
      maxToRenderPerBatch={BATCH_ROWS}
      updateCellsBatchingPeriod={16}
      windowSize={WINDOW_SIZE}
      removeClippedSubviews={false}
      contentContainerStyle={contentContainerStyle}
      onScroll={handleScroll}
      scrollEventThrottle={16}
    />
  );
}

/**
 * Smoothly shrinks a single removed slot's height to 0 on the UI thread so
 * FlatList's flex layout pulls every row below up in lockstep. Idle rows render
 * their children directly to avoid per-row Reanimated allocations while scrolling.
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
  if (!collapsed) return <>{children}</>;
  return <CollapsingView height={fullHeight}>{children}</CollapsingView>;
}

function CollapsingView({
  height: fullHeight,
  children,
}: {
  height: number;
  children: React.ReactNode;
}) {
  const styles = useStyles();
  const progress = useSharedValue(1);
  useLayoutEffect(() => {
    progress.set(withTiming(0, { duration: REMOVE_COLLAPSE_MS, easing: REMOVE_EASING }));
    return () => cancelAnimation(progress);
  }, [progress]);
  const animStyle = useAnimatedStyle(() => {
    const p = progress.get();
    return { height: fullHeight * p, opacity: p };
  }, [fullHeight]);
  return (
    <Animated.View pointerEvents="none" style={[styles.collapsible, animStyle]}>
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
    collapsing,
    gap,
    movable,
    onRemote,
    remoteName,
    onPlay,
    onMenu,
    onMove,
    onRemove,
  }: {
    entry: TracklistEntryDto;
    role: Role;
    /** The moves one place up and down, for assistive technology. */
    up: Move | null;
    down: Move | null;
    paused: boolean;
    /** True while this row's height is collapsing to 0 after removal. */
    collapsing: boolean;
    /** The held row would be dropped here: the row is an empty place. */
    gap: boolean;
    /** Whether its grip shows: the list's frame takes a row by it. */
    movable: boolean;
    /** Whether the selected remote player has this track, or null when local. */
    onRemote: boolean | null;
    remoteName: string | null;
    onPlay: (position: number, entry: string) => void;
    onMenu: (entry: TracklistEntryDto, current: boolean, event: GestureResponderEvent) => void;
    onMove: (step: Move, entry: string) => void;
    onRemove: (position: number, entry: string) => void;
  }) {
    const styles = useStyles();
    const current = role === "current";
    const here = onRemote ?? entry.file === "local";
    // Moving and removing, for assistive technology; the long press opens the track's menu.
    const accessibilityActions = [
      ...(up != null ? [{ name: "moveUp", label: "Move up" }] : []),
      ...(down != null ? [{ name: "moveDown", label: "Move down" }] : []),
      ...(!current ? [{ name: "remove", label: "Remove from tracklist" }] : []),
    ];
    return (
      <CollapsibleSlot height={ROW_HEIGHT} collapsed={collapsing}>
        {/* A swipe to the left removes the row; the one playing stays. */}
        <SwipeRow
          onRemove={current || gap ? undefined : () => onRemove(entry.position, entry.entry)}
          resetKey={`${entry.position}:${entry.entry}`}
          list={SWIPE_LIST}
          leftEdge={movable && !gap ? GRIP_WIDTH : 0}
        >
          <View style={[styles.row, current && styles.rowCurrent]}>
            {gap ? <View style={styles.gap} /> : null}
            {/* A row that cannot move keeps its place, for the artwork to line up. */}
            <View accessible={false} style={styles.grip}>
              {movable && !gap ? <GripDots /> : null}
            </View>
            <Pressable
              accessibilityRole="button"
              accessibilityState={{ selected: current }}
              accessibilityActions={accessibilityActions}
              onAccessibilityAction={(event) => {
                switch (event.nativeEvent.actionName) {
                  case "moveUp":
                    if (up != null) onMove(up, entry.entry);
                    return;
                  case "moveDown":
                    if (down != null) onMove(down, entry.entry);
                    return;
                  case "remove":
                    onRemove(entry.position, entry.entry);
                    return;
                }
              }}
              accessibilityLabel={[
                entry.title,
                entry.artist,
                here ? null : onRemote == null ? "Not on this phone" : `Not on ${remoteName ?? "the remote player"}`,
                current ? "Playing now" : null,
              ]
                .filter(Boolean)
                .join(", ")}
              accessibilityHint={current ? "Starts it over. Long press for more actions" : "Plays it. Long press for more actions"}
              disabled={gap || collapsing}
              onPress={() => onPlay(entry.position, entry.entry)}
              onLongPress={collapsing ? undefined : (event) => onMenu(entry, current, event)}
              style={[styles.rowBody, gap && styles.hidden]}
            >
              <RowBody entry={entry} role={role} paused={paused} here={here} />
            </Pressable>
          </View>
        </SwipeRow>
      </CollapsibleSlot>
    );
  },
  (prev, next) =>
    prev.role === next.role &&
    sameMove(prev.up, next.up) &&
    sameMove(prev.down, next.down) &&
    prev.paused === next.paused &&
    prev.collapsing === next.collapsing &&
    prev.gap === next.gap &&
    prev.movable === next.movable &&
    prev.onRemote === next.onRemote &&
    prev.remoteName === next.remoteName &&
    prev.onPlay === next.onPlay &&
    prev.onMenu === next.onMenu &&
    prev.onMove === next.onMove &&
    prev.onRemove === next.onRemove &&
    prev.entry.id === next.entry.id &&
    prev.entry.entry === next.entry.entry &&
    prev.entry.title === next.entry.title &&
    prev.entry.artist === next.entry.artist &&
    sameArtwork(prev.entry.artwork, next.entry.artwork) &&
    prev.entry.durationMs === next.entry.durationMs &&
    prev.entry.file === next.entry.file &&
    prev.entry.position === next.entry.position,
);

/** A row's artwork, title, artist and duration. */
function RowBody({
  entry,
  role,
  paused,
  here,
}: {
  entry: TracklistEntryDto;
  role: Role;
  paused: boolean;
  here: boolean;
}) {
  const colors = useColors();
  const styles = useStyles();
  const current = role === "current";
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

/** Two columns of three square dots, as IBM Plex draws its dots. */
const GripDots = React.memo(function GripDots({ strong = false }: { strong?: boolean }) {
  const styles = useStyles();
  return (
    <View style={styles.dots}>
      {[0, 1, 2, 3, 4, 5].map((dot) => (
        <View key={dot} style={[styles.dot, strong && styles.dotStrong]} />
      ))}
    </View>
  );
});

/** The held row, lifted over the list, under the finger. */
function HeldRow({
  drag,
  travel,
  here,
}: {
  drag: Drag;
  travel: SharedValue<number>;
  here: boolean;
}) {
  const styles = useStyles();
  const follow = useAnimatedStyle(() => ({ transform: [{ translateY: travel.get() }] }));
  return (
    <Animated.View pointerEvents="none" style={[styles.held, { top: drag.top }, follow]}>
      <View style={styles.grip}>
        <GripDots strong />
      </View>
      <View style={styles.rowBody}>
        <RowBody entry={drag.entry} role={drag.role} paused={false} here={here} />
      </View>
    </Animated.View>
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
  // As high as the header: a touch is not taken outside it.
  currentButton: {
    height: PLAYER_TOP_HEIGHT,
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
  // The whole row, edge to edge, in a flat tint of the accent.
  gap: {
    ...StyleSheet.absoluteFill,
    marginVertical: 1,
    backgroundColor: colors.accentTint,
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
