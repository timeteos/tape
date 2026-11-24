import React, {
  useCallback,
  useEffect,
  useLayoutEffect,
  useMemo,
  useRef,
  useState,
} from "react";
import {
  Image,
  Modal,
  Pressable,
  StyleSheet,
  Text,
  View,
} from "react-native";
import { FlashList, type FlashListRef } from "@shopify/flash-list";
import { SafeAreaView, useSafeAreaInsets } from "react-native-safe-area-context";

import { act } from "@/src/components/Downloads";
import { tapeMobileClient, type TracklistPlace } from "@/src/tape/client";
import { formatTime, plural } from "@/src/tape/format";
import type { TracklistDto, TracklistEntryDto } from "@/src/tape/types";
import { imageUri } from "@/src/tape/useAppSnapshot";
import SharedIcon from "./SharedIcon";
import { colors } from "./theme";

const ROW_HEIGHT = 56;
const HEADER_HEIGHT = 48;
/** Rows the core sends in one page (a page follows the current track by default). */
const PAGE_ROWS = 50;
/** Rows asked for before the first one on screen. */
const LEAD_ROWS = 10;

type Role = "history" | "current" | "queue" | "next";
type Segment = { role: Role; label: string; start: number; count: number };
/** The list's order: History, Now playing, Queue and Next up, each under a header. */
type Layout = {
  segments: Segment[];
  count: number;
  /** The current entry's tape index, or -1 when nothing is current. */
  cur: number;
  total: number;
  queue: number;
};
type Item =
  | { kind: "header"; segment: Segment }
  | { kind: "row"; role: Role; index: number; place: TracklistPlace };

function buildLayout(tracklist: TracklistDto): Layout {
  const cur = tracklist.head ?? -1;
  const total = tracklist.totalCount;
  const sections: [Role, string, number][] = [
    ["history", "History", Math.max(0, cur)],
    ["current", "Now playing", cur >= 0 && cur < total ? 1 : 0],
    ["queue", "Queue", tracklist.addedCount],
    ["next", "Next up", Math.max(0, total - (cur + 1))],
  ];
  const segments: Segment[] = [];
  let count = 0;
  for (const [role, label, rows] of sections) {
    if (rows === 0) continue;
    segments.push({ role, label, start: count, count: rows });
    count += 1 + rows;
  }
  return { segments, count, cur, total, queue: tracklist.addedCount };
}

function rowIndex(layout: Layout, segment: Segment, position: number) {
  const i = position - segment.start - 1;
  switch (segment.role) {
    case "history":
    case "queue":
      return i;
    case "current":
      return layout.cur;
    case "next":
      return layout.cur + 1 + i;
  }
}

function itemAt(layout: Layout, position: number): Item {
  const segment =
    layout.segments.find((s) => position < s.start + 1 + s.count) ??
    layout.segments[layout.segments.length - 1];
  if (position === segment.start) return { kind: "header", segment };
  const index = rowIndex(layout, segment, position);
  return {
    kind: "row",
    role: segment.role,
    index,
    place: { kind: segment.role === "queue" ? "added" : "tape", index },
  };
}

function itemKey(layout: Layout, position: number) {
  const item = itemAt(layout, position);
  return item.kind === "header"
    ? `header-${item.segment.role}`
    : `${item.place.kind}-${item.index}`;
}

/** Where the list opens: on the current entry, or the queue when none is. */
function startPosition(layout: Layout) {
  const segment =
    layout.segments.find((s) => s.role === "current") ??
    layout.segments.find((s) => s.role === "queue");
  return segment?.start ?? 0;
}

/** The entries a row can trade places with; the current entry never moves. */
function neighbours(layout: Layout, role: Role, index: number) {
  const tape = (i: number): TracklistPlace => ({ kind: "tape", index: i });
  const added = (i: number): TracklistPlace => ({ kind: "added", index: i });
  const afterQueue = layout.cur + 1 < layout.total ? tape(layout.cur + 1) : null;
  switch (role) {
    case "history":
      return {
        up: index > 0 ? tape(index - 1) : null,
        down: index + 1 < layout.cur ? tape(index + 1) : null,
      };
    case "queue":
      return {
        up: index > 0 ? added(index - 1) : null,
        down: index + 1 < layout.queue ? added(index + 1) : afterQueue,
      };
    case "next":
      return {
        up:
          index - 1 > layout.cur
            ? tape(index - 1)
            : layout.queue > 0
              ? added(layout.queue - 1)
              : null,
        down: index + 1 < layout.total ? tape(index + 1) : null,
      };
    case "current":
      return { up: null, down: null };
  }
}

/** The entry at a place, or null while its page is not loaded. */
export function entryAt(tracklist: TracklistDto, place: TracklistPlace) {
  if (place.kind === "added") {
    return place.index >= tracklist.addedStart && place.index < tracklist.addedEnd
      ? tracklist.added[place.index - tracklist.addedStart]
      : null;
  }
  return place.index >= tracklist.visibleStart && place.index < tracklist.visibleEnd
    ? tracklist.rows[place.index - tracklist.visibleStart]
    : null;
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
  role: Role;
  index: number;
  title: string;
  /** The entry the sheet was opened on: the sheet closes when another is there. */
  id: string;
  /** What the places were taken from: the sheet closes when it changes. */
  head: number | null;
  total: number;
  queue: number;
};

/** The Tracklist page: what was played, what plays and what is to come. */
export default function Tracklist({
  tracklist,
  paused,
  onBack,
}: {
  tracklist: TracklistDto;
  paused: boolean;
  onBack: () => void;
}) {
  const layout = useMemo(() => buildLayout(tracklist), [tracklist]);
  const list = useRef<FlashListRef<number>>(null);
  const [actions, setActions] = useState<Actions | null>(null);

  // The pages follow the current track while the page is open and after.
  useEffect(() => {
    act(() => tapeMobileClient.readTracklistPage(null, 0));
    return () => {
      tapeMobileClient.readTracklistPage(null, 0).catch(() => {});
    };
  }, []);

  // The list covers the whole tracklist; the core loads a page of it around
  // what is on screen.
  const latest = useRef({ tracklist, layout });
  useLayoutEffect(() => {
    latest.current = { tracklist, layout };
  });
  const viewable = useRef<{ first: number; last: number } | null>(null);
  const requested = useRef<string | null>(null);
  const { visibleStart, visibleEnd, addedStart, addedEnd } = tracklist;
  useEffect(() => {
    // A page arrived (or the window moved): ask again if still needed.
    requested.current = null;
  }, [visibleStart, visibleEnd, addedStart, addedEnd]);
  const ensurePages = useCallback(() => {
    const range = viewable.current;
    if (range == null) return;
    const { tracklist: t, layout: l } = latest.current;
    let tape: [number, number] | null = null;
    let added: [number, number] | null = null;
    for (const segment of l.segments) {
      const first = Math.max(range.first, segment.start + 1);
      const last = Math.min(range.last, segment.start + segment.count);
      if (first > last) continue;
      const span: [number, number] = [
        rowIndex(l, segment, first),
        rowIndex(l, segment, last),
      ];
      if (segment.role === "queue") added = span;
      else tape = [Math.min(tape?.[0] ?? span[0], span[0]), Math.max(tape?.[1] ?? span[1], span[1])];
    }
    const tapeLoaded =
      tape == null || (tape[0] >= t.visibleStart && tape[1] < t.visibleEnd);
    const addedLoaded =
      added == null || (added[0] >= t.addedStart && added[1] < t.addedEnd);
    if (tapeLoaded && addedLoaded) return;
    let tapeStart: number | null;
    if (tapeLoaded) tapeStart = following(t) ? null : t.visibleStart;
    else {
      const head = t.head ?? 0;
      tapeStart =
        tape![0] >= head - PAGE_ROWS && tape![1] <= head + PAGE_ROWS
          ? null
          : Math.max(0, tape![0] - LEAD_ROWS);
    }
    const addedPage = addedLoaded ? t.addedStart : Math.max(0, added![0] - LEAD_ROWS);
    const key = `${tapeStart}:${addedPage}`;
    if (requested.current === key) return;
    requested.current = key;
    act(() => tapeMobileClient.readTracklistPage(tapeStart, addedPage));
  }, []);
  useEffect(ensurePages, [ensurePages, tracklist]);
  const onViewableItemsChanged = useCallback(
    ({ viewableItems }: { viewableItems: { index?: number | null }[] }) => {
      const indices = viewableItems
        .map((v) => v.index)
        .filter((i): i is number => i != null);
      if (indices.length === 0) return;
      viewable.current = {
        first: Math.min(...indices),
        last: Math.max(...indices),
      };
      ensurePages();
    },
    [ensurePages],
  );

  const onPlay = useCallback(
    (place: TracklistPlace) =>
      act(() => tapeMobileClient.activateTracklistEntry(place)),
    [],
  );
  const onMove = useCallback((role: Role, index: number, to: "up" | "down") => {
    const neighbour = neighbours(latest.current.layout, role, index)[to];
    if (neighbour == null) return;
    const own: TracklistPlace = {
      kind: role === "queue" ? "added" : "tape",
      index,
    };
    act(() => tapeMobileClient.swapTracklistPlaces(own, neighbour));
  }, []);
  const onRemove = useCallback(
    (index: number) => act(() => tapeMobileClient.removeQueuedEntry(index)),
    [],
  );
  const onActions = useCallback(
    (role: Role, index: number, title: string, id: string) => {
    const { tracklist: t } = latest.current;
    setActions({
      role,
      index,
      title,
      id,
      head: t.head,
      total: t.totalCount,
      queue: t.addedCount,
    });
    },
    [],
  );
  // Places are those of the snapshot the sheet was opened on, and of its entry.
  const stale =
    actions != null &&
    (actions.head !== tracklist.head ||
      actions.total !== tracklist.totalCount ||
      actions.queue !== tracklist.addedCount ||
      (entryAt(tracklist, {
        kind: actions.role === "queue" ? "added" : "tape",
        index: actions.index,
      })?.id ?? actions.id) !== actions.id);
  useEffect(() => {
    // eslint-disable-next-line react-hooks/set-state-in-effect
    if (stale) setActions(null);
  }, [stale]);

  const positions = useMemo(
    () => Array.from({ length: layout.count }, (_, i) => i),
    [layout.count],
  );
  const goToCurrent = () =>
    list.current?.scrollToIndex({ index: startPosition(layout), animated: true });
  const renderItem = useCallback(
    ({ item: position }: { item: number }) => {
      const item = itemAt(layout, position);
      if (item.kind === "header") {
        return <SectionHeader segment={item.segment} />;
      }
      const entry = entryAt(tracklist, item.place);
      if (entry == null) return <PlaceholderRow position={position} />;
      const around = neighbours(layout, item.role, item.index);
      return (
        <TracklistRow
          entry={entry}
          role={item.role}
          index={item.index}
          canUp={around.up != null}
          canDown={around.down != null}
          paused={paused}
          onPlay={onPlay}
          onActions={onActions}
          onMove={onMove}
          onRemove={onRemove}
        />
      );
    },
    [layout, tracklist, paused, onPlay, onActions, onMove, onRemove],
  );
  const keyExtractor = useCallback(
    (position: number) => itemKey(layout, position),
    [layout],
  );
  const getItemType = useCallback(
    (position: number) => itemAt(layout, position).kind,
    [layout],
  );
  // What the header counts: the tape and the queue.
  const empty = layout.count === 0;
  return (
    <SafeAreaView style={styles.screen} edges={["top", "bottom", "left", "right"]}>
      <View style={styles.header}>
        <Pressable
          accessibilityRole="button"
          accessibilityLabel="Back to the player"
          onPress={onBack}
          style={({ pressed }) => [styles.headerButton, pressed && styles.pressed]}
        >
          <SharedIcon name="chevronLeft" size={26} color={colors.text} />
        </Pressable>
        <View style={styles.headerText}>
          <Text accessibilityRole="header" style={styles.headerTitle}>
            Tracklist
          </Text>
          <Text style={styles.headerCount}>
            {plural(layout.total + layout.queue, "track")}
          </Text>
        </View>
        <Pressable
          accessibilityRole="button"
          accessibilityLabel="Scroll to the current track"
          disabled={empty}
          onPress={goToCurrent}
          style={({ pressed }) => [
            styles.currentButton,
            empty && styles.disabled,
            pressed && styles.pressed,
          ]}
        >
          <Text style={styles.link}>Current</Text>
        </Pressable>
      </View>
      {empty ? (
        <View style={styles.empty}>
          <Text style={styles.emptyText}>The tracklist is empty.</Text>
        </View>
      ) : (
        <PositionList
          listRef={list}
          layout={layout}
          positions={positions}
          extraData={tracklist}
          renderItem={renderItem}
          keyExtractor={keyExtractor}
          getItemType={getItemType}
          onViewableItemsChanged={onViewableItemsChanged}
        />
      )}
      <RowActions
        target={stale ? null : actions}
        layout={layout}
        onMove={onMove}
        onRemove={onRemove}
        onClose={() => setActions(null)}
      />
    </SafeAreaView>
  );
}

const VIEWABILITY = { minimumViewTime: 150, itemVisiblePercentThreshold: 50 };

/**
 * The list itself. It is mounted only while there is something to list, so
 * each mount opens on the current entry of the data it gets.
 */
function PositionList({
  listRef,
  layout,
  positions,
  extraData,
  renderItem,
  keyExtractor,
  getItemType,
  onViewableItemsChanged,
}: {
  listRef: React.RefObject<FlashListRef<number> | null>;
  layout: Layout;
  positions: number[];
  extraData: TracklistDto;
  renderItem: (info: { item: number }) => React.ReactElement;
  keyExtractor: (position: number) => string;
  getItemType: (position: number) => Item["kind"];
  onViewableItemsChanged: (info: {
    viewableItems: { index?: number | null }[];
  }) => void;
}) {
  const [initialIndex] = useState(() =>
    Math.max(0, Math.min(startPosition(layout), positions.length - 1)),
  );
  return (
    <FlashList<number>
      ref={listRef}
      data={positions}
      extraData={extraData}
      renderItem={renderItem}
      keyExtractor={keyExtractor}
      getItemType={getItemType}
      initialScrollIndex={initialIndex}
      drawDistance={ROW_HEIGHT * 12}
      onViewableItemsChanged={onViewableItemsChanged}
      viewabilityConfig={VIEWABILITY}
    />
  );
}

function SectionHeader({ segment }: { segment: Segment }) {
  const clear =
    segment.role === "queue"
      ? { label: "Clear queue", run: () => tapeMobileClient.clearQueue() }
      : segment.role === "next"
        ? { label: "Clear", run: () => tapeMobileClient.clearTracklist() }
        : null;
  return (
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
  );
}

const PlaceholderRow = React.memo(function PlaceholderRow({
  position,
}: {
  position: number;
}) {
  return (
    <View style={styles.row}>
      <View style={styles.artwork} />
      <View style={styles.info}>
        <View style={[styles.skeleton, { width: `${45 + ((position * 37) % 35)}%` }]} />
        <View style={[styles.skeleton, styles.skeletonShort]} />
      </View>
    </View>
  );
});

const TracklistRow = React.memo(
  function TracklistRow({
    entry,
    role,
    index,
    canUp,
    canDown,
    paused,
    onPlay,
    onActions,
    onMove,
    onRemove,
  }: {
    entry: TracklistEntryDto;
    role: Role;
    index: number;
    canUp: boolean;
    canDown: boolean;
    paused: boolean;
    onPlay: (place: TracklistPlace) => void;
    onActions: (role: Role, index: number, title: string, id: string) => void;
    onMove: (role: Role, index: number, to: "up" | "down") => void;
    onRemove: (index: number) => void;
  }) {
    const current = role === "current";
    const here = entry.file === "local";
    // The actions of the long-press sheet, for assistive technology.
    const accessibilityActions = [
      ...(canUp ? [{ name: "moveUp", label: "Move up" }] : []),
      ...(canDown ? [{ name: "moveDown", label: "Move down" }] : []),
      ...(role === "queue"
        ? [{ name: "remove", label: "Remove from queue" }]
        : []),
    ];
    return (
      <Pressable
        accessibilityRole="button"
        accessibilityState={{ selected: current }}
        accessibilityActions={accessibilityActions}
        onAccessibilityAction={(event) => {
          switch (event.nativeEvent.actionName) {
            case "moveUp":
              return onMove(role, index, "up");
            case "moveDown":
              return onMove(role, index, "down");
            case "remove":
              return onRemove(index);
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
        onPress={() => onPlay(entry.place)}
        onLongPress={
          current ? undefined : () => onActions(role, index, entry.title, entry.id)
        }
        style={[styles.row, current && styles.rowCurrent]}
      >
        <View style={[styles.artwork, !here && styles.dimmed]}>
          {entry.artworkPath ? (
            <Image source={{ uri: imageUri(entry.artworkPath) }} style={styles.artworkImage} />
          ) : (
            <View accessible={false} style={styles.artworkImage}>
              <SharedIcon name="music" size={16} color={colors.faint} />
            </View>
          )}
          {current && (
            <View style={styles.artworkOverlay}>
              <SharedIcon
                name={paused ? "pause" : "playing"}
                size={16}
                color={colors.accent}
              />
            </View>
          )}
        </View>
        <View style={[styles.info, !here && styles.dimmed]}>
          <Text
            numberOfLines={1}
            style={[
              styles.title,
              role === "history" && styles.historyText,
              current && styles.currentText,
            ]}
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
      </Pressable>
    );
  },
  (prev, next) =>
    prev.role === next.role &&
    prev.index === next.index &&
    prev.canUp === next.canUp &&
    prev.canDown === next.canDown &&
    prev.paused === next.paused &&
    prev.onPlay === next.onPlay &&
    prev.onActions === next.onActions &&
    prev.onMove === next.onMove &&
    prev.onRemove === next.onRemove &&
    prev.entry.id === next.entry.id &&
    prev.entry.title === next.entry.title &&
    prev.entry.artist === next.entry.artist &&
    prev.entry.artworkPath === next.entry.artworkPath &&
    prev.entry.durationMs === next.entry.durationMs &&
    prev.entry.file === next.entry.file &&
    prev.entry.place.kind === next.entry.place.kind &&
    prev.entry.place.index === next.entry.place.index,
);

/** The actions of a long-pressed row, in a sheet. */
function RowActions({
  target,
  layout,
  onMove,
  onRemove,
  onClose,
}: {
  target: Actions | null;
  layout: Layout;
  onMove: (role: Role, index: number, to: "up" | "down") => void;
  onRemove: (index: number) => void;
  onClose: () => void;
}) {
  const insets = useSafeAreaInsets();
  const around = target == null ? null : neighbours(layout, target.role, target.index);
  const move = (to: "up" | "down") => {
    if (target == null) return;
    onClose();
    onMove(target.role, target.index, to);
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
          disabled={around?.up == null}
          onPress={() => move("up")}
        />
        <ActionRow
          text="Move down"
          disabled={around?.down == null}
          onPress={() => move("down")}
        />
        {target?.role === "queue" && (
          <ActionRow
            text="Remove from queue"
            danger
            onPress={() => {
              onClose();
              onRemove(target.index);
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
      <Text style={[styles.actionText, danger && { color: colors.error }]}>{text}</Text>
    </Pressable>
  );
}

const styles = StyleSheet.create({
  screen: { flex: 1, backgroundColor: colors.background },
  header: {
    flexDirection: "row",
    alignItems: "center",
    height: 56,
    paddingHorizontal: 8,
  },
  headerButton: {
    width: 44,
    height: 44,
    alignItems: "center",
    justifyContent: "center",
  },
  headerText: { flex: 1, marginLeft: 4 },
  headerTitle: { color: colors.text, fontSize: 18, fontWeight: "700" },
  headerCount: { color: colors.muted, fontSize: 12 },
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
    flexDirection: "row",
    alignItems: "flex-end",
    justifyContent: "space-between",
    paddingHorizontal: 16,
    paddingBottom: 8,
  },
  sectionTitle: { color: colors.text, fontSize: 14, fontWeight: "700" },
  sectionCount: { color: colors.muted, fontWeight: "400" },
  row: {
    height: ROW_HEIGHT,
    flexDirection: "row",
    alignItems: "center",
    paddingHorizontal: 16,
  },
  rowCurrent: { backgroundColor: colors.accentTint },
  artwork: {
    width: 40,
    height: 40,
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
    fontVariant: ["tabular-nums"],
  },
  dimmed: { opacity: 0.45 },
  skeleton: { height: 10, borderRadius: 5, backgroundColor: colors.surface },
  skeletonShort: { width: "30%", marginTop: 8 },
  dim: { flex: 1, backgroundColor: "rgba(0, 0, 0, 0.6)" },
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
  actionText: { color: colors.text, fontSize: 15 },
  disabled: { opacity: 0.35 },
  pressed: { opacity: 0.65 },
});
