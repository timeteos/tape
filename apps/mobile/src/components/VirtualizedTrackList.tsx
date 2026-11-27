import React, {
  createContext,
  useCallback,
  useContext,
  useMemo,
  useRef,
} from "react";
import { Image, Pressable, StyleSheet, View, type GestureResponderEvent } from "react-native";
import { Text } from "./Text";
import SharedIcon from "./SharedIcon";
import { FlashList, type FlashListRef } from "@shopify/flash-list";
import Animated, { type SharedValue } from "react-native-reanimated";
import { TopInset } from "./CollapsingCatalog";
import { useCatalogListScroll, type ScrollMemory } from "./scrollMemory";
import Rail, { railPadding, RAIL_WIDTH } from "./Rail";
import { act, fileLabel, TrackFileIcon } from "@/src/components/Downloads";
import { pressFile } from "@/src/tape/downloads";
import { imageUri, useRailSide } from "@/src/tape/useAppSnapshot";
import type { RailSideDto, TrackDataDto, TrackRowDto } from "@/src/tape/types";
import {
  isPlaceholder,
  useViewableRange,
  useWindowedRows,
  type PlaceholderItem,
} from "./useWindowedRows";
import { fonts, makeStyles, useColors } from "./theme";

const TRACK_ROW_HEIGHT = 64;

const AnimatedFlashList = Animated.createAnimatedComponent(FlashList<ListItem>);

type ListItem = TrackRowDto | PlaceholderItem;

type VirtualizedTrackListProps = {
  trackData: TrackDataDto;
  /** Whether only what is on this phone is listed: it changes the empty text, and the core starts the listing anew. */
  localOnly: boolean;
  currentTrackId: string | null;
  onPlay: (track: TrackRowDto) => void;
  /** A long press: the track's menu opens where it was. */
  onLongPress: (track: TrackRowDto, event: GestureResponderEvent) => void;
  onVisibleRangeChange: (start: number, end: number) => void;
  /** The listing shown, and the offsets kept for the ones seen. */
  scrollKey: string;
  scrollMemory: ScrollMemory;
  /** What the top of the Library covers: the list starts under it. */
  topInset: number;
  /** Receives the list's scroll offset. */
  scrollY: SharedValue<number>;
};

// --- Track list context: the rows' actions (stable callbacks) ---
type TrackListContextValue = {
  onPlay: (track: TrackRowDto) => void;
  onLongPress: (track: TrackRowDto, event: GestureResponderEvent) => void;
};

const TrackListContext = createContext<TrackListContextValue | null>(null);

// --- PlaceholderRow ---
const PlaceholderRow = React.memo<{ index: number }>(({ index }) => {
  const styles = useStyles();
  return (
    <View style={[styles.trackRow, styles.placeholderRow]}>
      <View style={styles.artwork} />
      <View style={styles.trackInfo}>
        <View style={[styles.skeleton, { width: `${45 + ((index * 37) % 35)}%` }]} />
        <View style={[styles.skeleton, styles.skeletonShort]} />
      </View>
    </View>
  );
});
PlaceholderRow.displayName = "PlaceholderRow";

// --- MemoizedTrackRow ---
const MemoizedTrackRow = React.memo<{ track: TrackRowDto; current: boolean; railSide: RailSideDto }>(
  ({ track, current, railSide }) => {
    const styles = useStyles();
    const colors = useColors();
    const ctx = useContext(TrackListContext)!;
    const local = track.file === "local";
    const fileSlot = (
      <View style={styles.fileIcon}>
        <TrackFileIcon track={track} />
      </View>
    );

    return (
      <Pressable
        style={[styles.trackRow, railPadding[railSide], current && styles.trackRowCurrent]}
        // What is on this phone plays; a tap on another row acts on its file.
        accessibilityLabel={`${track.title}. ${local ? "Play" : fileLabel(track)}`}
        onPress={() => (local ? ctx.onPlay(track) : act(() => pressFile(track)))}
        onLongPress={(event) => ctx.onLongPress(track, event)}
      >
        {railSide === "right" && fileSlot}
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

        <Text style={styles.trackDuration}>{track.durationLabel}</Text>
        {railSide === "left" && fileSlot}
      </Pressable>
    );
  },
  (prev, next) =>
    prev.current === next.current &&
    prev.railSide === next.railSide &&
    prev.track.id === next.track.id &&
    prev.track.title === next.track.title &&
    prev.track.artist === next.track.artist &&
    prev.track.album === next.track.album &&
    prev.track.albumId === next.track.albumId &&
    prev.track.artistId === next.track.artistId &&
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
  localOnly,
  currentTrackId,
  onPlay,
  onLongPress,
  onVisibleRangeChange,
  scrollKey,
  scrollMemory,
  topInset,
  scrollY,
}: VirtualizedTrackListProps) {
  const styles = useStyles();
  const railSide = useRailSide();
  const list = useRef<FlashListRef<ListItem>>(null);
  const { onLayout, scrollProps, railProps } = useCatalogListScroll({
    list,
    scrollKey,
    memory: scrollMemory,
    scrollY,
    topInset,
    contentTop: topInset,
    rowHeight: TRACK_ROW_HEIGHT,
    columns: 1,
    bottom: 0,
    total: trackData.totalCount,
  });

  const listData = useWindowedRows(trackData);

  const renderItem = useCallback(({ item }: { item: ListItem }) => {
    if (isPlaceholder(item)) {
      return <PlaceholderRow index={item.index} />;
    }
    return <MemoizedTrackRow track={item} current={item.id === currentTrackId} railSide={railSide} />;
  }, [currentTrackId, railSide]);

  const keyExtractor = useCallback((item: ListItem) => item.id, []);

  const onViewableItemsChanged = useViewableRange(onVisibleRangeChange);

  const contextValue = useMemo(() => ({ onPlay, onLongPress }), [onPlay, onLongPress]);

  return (
    <TrackListContext.Provider value={contextValue}>
      <View style={styles.list} onLayout={onLayout}>
      <AnimatedFlashList
        ref={list}
        {...scrollProps}
        ListHeaderComponent={<TopInset height={topInset} />}
        data={listData}
        renderItem={renderItem}
        keyExtractor={keyExtractor}
        drawDistance={TRACK_ROW_HEIGHT * 16}
        // drawDistance=3000
        ListEmptyComponent={
          <Text style={styles.empty}>
            {localOnly ? "Nothing on this phone yet." : "No songs match this selection."}
          </Text>
        }
        onViewableItemsChanged={onViewableItemsChanged}
        viewabilityConfig={{
          minimumViewTime: 200,
          itemVisiblePercentThreshold: 50,
        }}
      />
      <Rail rail={trackData.rail} side={railSide} {...railProps} />
      </View>
    </TrackListContext.Provider>
  );
}

const useStyles = makeStyles((colors) => ({
  list: { flex: 1 },
  trackRow: {
    flexDirection: "row",
    alignItems: "center",
    height: TRACK_ROW_HEIGHT,
  },
  placeholderRow: { paddingHorizontal: RAIL_WIDTH },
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
  trackDuration: {
    marginLeft: 12,
    color: colors.muted,
    fontSize: 12,
    fontFamily: fonts.mono,
    fontVariant: ["tabular-nums"],
  },
  remoteText: { color: colors.muted },
  fileIcon: { width: RAIL_WIDTH, alignItems: "center" },
  skeleton: {
    height: 10,
    borderRadius: 5,
    backgroundColor: colors.surface,
  },
  empty: { color: colors.secondary, paddingVertical: 24, textAlign: "center" },
  skeletonShort: { width: "30%", marginTop: 8 },
}));

export default VirtualizedTrackList;
