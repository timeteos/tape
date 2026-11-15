import React, {
  createContext,
  useCallback,
  useContext,
  useEffect,
  useLayoutEffect,
  useMemo,
  useRef,
} from "react";
import {
  Image,
  Pressable,
  StyleSheet,
  Text,
  View,
} from "react-native";
import SharedIcon from "./SharedIcon";
import { colors } from "./theme";
import { FlashList, type FlashListRef } from "@shopify/flash-list";
import { act, fileLabel, TrackFileIcon } from "@/src/components/Downloads";
import { pressFile } from "@/src/tape/downloads";
import { imageUri } from "@/src/tape/useAppSnapshot";
import type { TrackDataDto, TrackRowDto } from "@/src/tape/types";

const TRACK_ROW_HEIGHT = 64;

type PlaceholderItem = {
  id: string;
  placeholder: true;
  index: number;
};

type ListItem = TrackRowDto | PlaceholderItem;

type VirtualizedTrackListProps = {
  trackData: TrackDataDto;
  /** Whether this list is the one shown: it starts at the top then. */
  active: boolean;
  currentTrackId: string | null;
  onPlay: (track: TrackRowDto) => void;
  onLongPress: (track: TrackRowDto) => void;
  onVisibleRangeChange: (start: number, end: number) => void;
};

function isPlaceholder(item: ListItem): item is PlaceholderItem {
  return "placeholder" in item && item.placeholder === true;
}

// --- Track list context: the rows' actions (stable callbacks) ---
type TrackListContextValue = {
  onPlay: (track: TrackRowDto) => void;
  onLongPress: (track: TrackRowDto) => void;
};

const TrackListContext = createContext<TrackListContextValue | null>(null);

// --- PlaceholderRow ---
const PlaceholderRow = React.memo<{ index: number }>(({ index }) => (
  <View style={styles.trackRow}>
    <View style={styles.artwork} />
    <View style={styles.trackInfo}>
      <View style={[styles.skeleton, { width: `${45 + ((index * 37) % 35)}%` }]} />
      <View style={[styles.skeleton, styles.skeletonShort]} />
    </View>
  </View>
));
PlaceholderRow.displayName = "PlaceholderRow";

// --- MemoizedTrackRow ---
const MemoizedTrackRow = React.memo<{ track: TrackRowDto; current: boolean }>(
  ({ track, current }) => {
    const ctx = useContext(TrackListContext)!;
    const local = track.file === "local";

    return (
      <Pressable
        style={[styles.trackRow, current && styles.trackRowCurrent]}
        // What is on this phone plays; a tap on another row acts on its file.
        accessibilityLabel={`${track.title}. ${local ? "Play" : fileLabel(track)}`}
        onPress={() => (local ? ctx.onPlay(track) : act(() => pressFile(track)))}
        onLongPress={() => ctx.onLongPress(track)}
      >
        <View style={styles.artwork}>
          {track.artworkPath ? (
            <Image source={{ uri: imageUri(track.artworkPath) }} style={styles.artworkImage} />
          ) : null}
          {current ? (
            <View style={styles.artworkOverlay}>
              <SharedIcon name="pause" size={16} color={colors.accent} />
            </View>
          ) : null}
        </View>

        <View style={styles.trackInfo}>
          <Text
            style={[
              styles.trackTitle,
              !local && styles.remoteText,
              current && styles.currentText,
            ]}
            numberOfLines={1}
          >
            {track.title ?? "Unknown Title"}
          </Text>
          <Text style={styles.trackSubtitle} numberOfLines={1}>
            {[track.artist, track.album].filter(Boolean).join(" · ") ||
              "Unknown Artist"}
          </Text>
        </View>

        <View style={styles.trackRight}>
          <Text style={styles.trackDuration}>{track.durationLabel}</Text>
          <View style={styles.fileIcon}>
            <TrackFileIcon track={track} />
          </View>
        </View>
      </Pressable>
    );
  },
  (prev, next) =>
    prev.current === next.current &&
    prev.track.id === next.track.id &&
    prev.track.title === next.track.title &&
    prev.track.artist === next.track.artist &&
    prev.track.album === next.track.album &&
    prev.track.artworkPath === next.track.artworkPath &&
    prev.track.durationLabel === next.track.durationLabel &&
    prev.track.blob === next.track.blob &&
    prev.track.file === next.track.file &&
    prev.track.failure === next.track.failure &&
    prev.track.reportedOn.join() === next.track.reportedOn.join(),
);
MemoizedTrackRow.displayName = "MemoizedTrackRow";

// --- VirtualizedTrackList ---
function VirtualizedTrackList({
  trackData,
  active,
  currentTrackId,
  onPlay,
  onLongPress,
  onVisibleRangeChange,
}: VirtualizedTrackListProps) {
  // The core shows the first rows again when the listing is shown or sorted
  // anew, so the list goes back to them rather than keep its offset.
  const list = useRef<FlashListRef<ListItem>>(null);
  const { sortAttribute, sortAscending } = trackData;
  useEffect(() => {
    if (active) list.current?.scrollToOffset({ offset: 0, animated: false });
  }, [active, sortAttribute, sortAscending]);

  // The list does not take a new viewability callback: it reads the latest.
  const onVisibleRangeChangeRef = useRef(onVisibleRangeChange);
  useLayoutEffect(() => {
    onVisibleRangeChangeRef.current = onVisibleRangeChange;
  });

  // Build flat data array: real rows + placeholders for out-of-window indices
  const listData: ListItem[] = useMemo(() => {
    const items: ListItem[] = new Array(trackData.totalCount);
    for (let i = 0; i < trackData.totalCount; i++) {
      if (i >= trackData.visibleStart && i < trackData.visibleEnd) {
        items[i] = trackData.rows[i - trackData.visibleStart];
      } else {
        items[i] = { id: `placeholder-${i}`, placeholder: true, index: i };
      }
    }
    return items;
  }, [trackData]);

  const renderItem = useCallback(({ item }: { item: ListItem }) => {
    if (isPlaceholder(item)) {
      return <PlaceholderRow index={item.index} />;
    }
    return <MemoizedTrackRow track={item} current={item.id === currentTrackId} />;
  }, [currentTrackId]);

  const keyExtractor = useCallback((item: ListItem) => item.id, []);

  const lastViewableReport = useRef(0);
  const onViewableItemsChanged = useCallback(
    ({ viewableItems }: { viewableItems: { index: number | null }[] }) => {
      const now = Date.now();
      if (viewableItems.length === 0) return;
      const indices = viewableItems
        .map((v) => v.index)
        .filter((i): i is number => i != null);
      if (indices.length === 0) return;
      const first = Math.min(...indices);
      const last = Math.max(...indices);

      // Log viewport position and timing between callbacks
      const dt = now - lastViewableReport.current;
      lastViewableReport.current = now;
      console.log(
        `[Perf] viewable ${first}-${last} (${indices.length} items) dt=${dt}ms`,
      );

      const overscan = 200;
      const start = Math.max(0, first - overscan);
      const end = last + overscan;
      onVisibleRangeChangeRef.current(start, end);
    },
    [],
  );

  const contextValue = useMemo(() => ({ onPlay, onLongPress }), [onPlay, onLongPress]);

  const overrideItemLayout = useCallback(
    (layout: { size?: number; span?: number }) => {
      layout.size = TRACK_ROW_HEIGHT;
    },
    [],
  );

  return (
    <TrackListContext.Provider value={contextValue}>
      <FlashList<ListItem>
        ref={list}
        data={listData}
        renderItem={renderItem}
        keyExtractor={keyExtractor}
        overrideItemLayout={overrideItemLayout}
        drawDistance={TRACK_ROW_HEIGHT * 16}
        // drawDistance=3000
        onViewableItemsChanged={onViewableItemsChanged}
        viewabilityConfig={{
          minimumViewTime: 200,
          itemVisiblePercentThreshold: 50,
        }}
      />
    </TrackListContext.Provider>
  );
}

const styles = StyleSheet.create({
  trackRow: {
    flexDirection: "row",
    alignItems: "center",
    height: TRACK_ROW_HEIGHT,
    paddingLeft: 8,
    paddingRight: 16,
  },
  trackRowCurrent: { backgroundColor: colors.accentTint },
  artwork: {
    width: 44,
    height: 44,
    borderRadius: 6,
    overflow: "hidden",
    backgroundColor: colors.surface,
  },
  artworkImage: { width: "100%", height: "100%" },
  artworkOverlay: {
    ...StyleSheet.absoluteFill,
    justifyContent: "center",
    alignItems: "center",
    backgroundColor: "rgba(0, 0, 0, 0.55)",
  },
  trackInfo: { flex: 1, minWidth: 0, marginLeft: 12, justifyContent: "center" },
  trackTitle: { color: colors.text, fontSize: 15, fontWeight: "500" },
  currentText: { color: colors.accent },
  trackSubtitle: { color: colors.muted, fontSize: 12, marginTop: 2 },
  trackRight: {
    flexDirection: "row",
    alignItems: "center",
    gap: 10,
    marginLeft: 12,
  },
  trackDuration: {
    color: colors.muted,
    fontSize: 12,
    fontVariant: ["tabular-nums"],
  },
  remoteText: { color: colors.muted },
  fileIcon: { width: 20, alignItems: "center" },
  skeleton: {
    height: 10,
    borderRadius: 5,
    backgroundColor: colors.surface,
  },
  skeletonShort: { width: "30%", marginTop: 8 },
});

export default VirtualizedTrackList;
