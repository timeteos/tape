import React, {
  createContext,
  useCallback,
  useContext,
  useLayoutEffect,
  useMemo,
  useRef,
} from "react";
import {
  Pressable,
  StyleSheet,
  Text,
  View,
} from "react-native";
import Svg, { Path } from "react-native-svg";
import { FlashList } from "@shopify/flash-list";
import { act, fileLabel, TrackFileIcon } from "@/src/components/Downloads";
import { pressFile } from "@/src/tape/downloads";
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
  <View style={styles.placeholderRow}>
    <Text style={styles.placeholderText}>Loading #{index}...</Text>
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
        <View style={styles.playButton}>
          {!local ? null : current ? (
            <Svg width={14} height={14} viewBox="0 0 24 24" fill="none">
              <Path d="M6 4h4v16H6zM14 4h4v16h-4z" fill="#4ADE80" />
            </Svg>
          ) : (
            <Svg width={14} height={14} viewBox="0 0 24 24" fill="none">
              <Path d="M5 3l14 9-14 9V3Z" fill="#8A9B8E" />
            </Svg>
          )}
        </View>

        <View style={styles.trackInfo}>
          <Text style={[styles.trackTitle, !local && styles.remoteText]} numberOfLines={1}>
            {track.title ?? "Unknown Title"}
          </Text>
          <Text style={styles.trackSubtitle} numberOfLines={1}>
            {[track.artist, track.album].filter(Boolean).join(" - ") ||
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
  currentTrackId,
  onPlay,
  onLongPress,
  onVisibleRangeChange,
}: VirtualizedTrackListProps) {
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
    minHeight: TRACK_ROW_HEIGHT,
    height: TRACK_ROW_HEIGHT,
    paddingHorizontal: 12,
    backgroundColor: "#1A1D1B",
  },
  trackRowCurrent: {
    backgroundColor: "#1E2E22",
  },
  playButton: {
    width: 32,
    height: 32,
    justifyContent: "center",
    alignItems: "center",
  },
  playButtonText: {
    color: "#F4F7F5",
    fontSize: 16,
    fontWeight: "bold",
  },
  trackInfo: {
    flex: 1,
    marginLeft: 8,
    justifyContent: "center",
  },
  trackTitle: {
    color: "#F4F7F5",
    fontSize: 14,
    fontWeight: "500",
  },
  trackSubtitle: {
    color: "#8A9B8E",
    fontSize: 12,
    marginTop: 2,
  },
  trackRight: {
    flexDirection: "row",
    alignItems: "center",
    gap: 8,
  },
  trackDuration: {
    color: "#8A9B8E",
    fontSize: 12,
  },
  remoteText: {
    color: "#7E8895",
  },
  fileIcon: {
    width: 20,
    alignItems: "center",
  },
  placeholderRow: {
    height: TRACK_ROW_HEIGHT,
    backgroundColor: "#2A1A1A",
    justifyContent: "center" as const,
    paddingHorizontal: 12,
  },
  placeholderText: {
    color: "#FF6666",
    fontSize: 12,
    fontWeight: "bold" as const,
  },
  separator: {
    height: 1,
    backgroundColor: "#2A2D2B",
  },
  emptyContainer: {
    flex: 1,
    justifyContent: "center",
    alignItems: "center",
    paddingVertical: 40,
  },
  emptyText: {
    color: "#8A9B8E",
    fontSize: 14,
  },
});

export default VirtualizedTrackList;
