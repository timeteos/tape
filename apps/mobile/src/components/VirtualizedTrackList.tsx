import React, {
  createContext,
  useCallback,
  useContext,
  useMemo,
  useRef,
} from "react";
import {
  ActivityIndicator,
  Pressable,
  StyleSheet,
  Text,
  View,
} from "react-native";
import Svg, { Path } from "react-native-svg";
import { FlashList } from "@shopify/flash-list";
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
  pendingAction: string | null;
  onPlay: (track: TrackRowDto) => void;
  onDownload: (track: TrackRowDto) => void;
  onSelect: (trackId: string) => void;
  onVisibleRangeChange: (start: number, end: number) => void;
};

function isPlaceholder(item: ListItem): item is PlaceholderItem {
  return "placeholder" in item && item.placeholder === true;
}

// --- Track list context (refs to avoid re-renders) ---
type TrackListContextValue = {
  pendingActionRef: React.RefObject<string | null>;
  onPlayRef: React.RefObject<(track: TrackRowDto) => void>;
  onDownloadRef: React.RefObject<(track: TrackRowDto) => void>;
  onSelectRef: React.RefObject<(trackId: string) => void>;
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
const MemoizedTrackRow = React.memo<{ track: TrackRowDto }>(
  ({ track }) => {
    const ctx = useContext(TrackListContext)!;
    const isCurrent = track.isCurrent;
    const isSelected = track.isSelected;
    const isPending = ctx.pendingActionRef.current === `download:${track.id}` || track.availability === "downloading";

    const rowStyle = [
      styles.trackRow,
      isSelected && styles.trackRowSelected,
      isCurrent && styles.trackRowCurrent,
    ];

    return (
      <Pressable
        style={rowStyle}
        onPress={track.availability === "readyLocal" ? () => ctx.onPlayRef.current(track) : undefined}
        onLongPress={track.availability === "readyLocal" ? () => ctx.onSelectRef.current(track.id) : undefined}
      >
        <View style={styles.playButton}>
          {track.availability !== "readyLocal" ? null : isCurrent ? (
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
          <Text style={styles.trackTitle} numberOfLines={1}>
            {track.title ?? "Unknown Title"}
          </Text>
          <Text style={styles.trackSubtitle} numberOfLines={1}>
            {[track.artist, track.album].filter(Boolean).join(" - ") ||
              "Unknown Artist"}
          </Text>
        </View>

        <View style={styles.trackRight}>
          <Text style={styles.trackDuration}>{track.durationLabel}</Text>
          {isPending ? (
            <ActivityIndicator size="small" color={styles.mutedText.color} />
          ) : track.availability === "readyLocal" ? (
            <Svg width={14} height={14} viewBox="0 0 24 24" fill="none">
              <Path
                d="M5 12l5 5L20 7"
                stroke="#4ADE80"
                strokeWidth={2.5}
                strokeLinecap="round"
                strokeLinejoin="round"
              />
            </Svg>
          ) : (
            <Pressable
              accessibilityLabel={`Download ${track.title}`}
              style={styles.downloadButton}
              onPress={(event) => { event.stopPropagation(); ctx.onDownloadRef.current(track); }}
            >
              <Svg width={16} height={16} viewBox="0 0 24 24" fill="none">
                <Path
                  d="M21 15v4a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2v-4M7 10l5 5 5-5M12 15V3"
                  stroke="#F4F7F5"
                  strokeWidth={2}
                  strokeLinecap="round"
                  strokeLinejoin="round"
                />
              </Svg>
            </Pressable>
          )}
        </View>
      </Pressable>
    );
  },
  (prev, next) =>
    prev.track.id === next.track.id &&
    prev.track.title === next.track.title &&
    prev.track.artist === next.track.artist &&
    prev.track.album === next.track.album &&
    prev.track.durationLabel === next.track.durationLabel &&
    prev.track.availability === next.track.availability &&
    prev.track.isCurrent === next.track.isCurrent &&
    prev.track.isSelected === next.track.isSelected,
);
MemoizedTrackRow.displayName = "MemoizedTrackRow";

// --- VirtualizedTrackList ---
function VirtualizedTrackList({
  trackData,
  pendingAction,
  onPlay,
  onDownload,
  onSelect,
  onVisibleRangeChange,
}: VirtualizedTrackListProps) {
  const onVisibleRangeChangeRef = useRef(onVisibleRangeChange);
  onVisibleRangeChangeRef.current = onVisibleRangeChange;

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
    return <MemoizedTrackRow track={item} />;
  }, []);

  const keyExtractor = useCallback((item: ListItem) => item.id, []);

  const lastViewableReport = useRef(0);
  const onViewableItemsChanged = useCallback(
    ({ viewableItems }: { viewableItems: Array<{ index: number | null }> }) => {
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

  const contextValue = useRef<TrackListContextValue>({
    pendingActionRef: { current: pendingAction },
    onPlayRef: { current: onPlay },
    onDownloadRef: { current: onDownload },
    onSelectRef: { current: onSelect },
  }).current;

  contextValue.pendingActionRef.current = pendingAction;
  contextValue.onPlayRef.current = onPlay;
  contextValue.onDownloadRef.current = onDownload;
  contextValue.onSelectRef.current = onSelect;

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
  trackRowSelected: {
    backgroundColor: "#2A3A2E",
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
  downloadButton: {
    backgroundColor: "#3A5A3E",
    width: 28,
    height: 28,
    borderRadius: 14,
    justifyContent: "center",
    alignItems: "center",
  },
  downloadButtonText: {
    color: "#F4F7F5",
    fontSize: 14,
  },
  mutedText: {
    color: "#8A9B8E",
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
