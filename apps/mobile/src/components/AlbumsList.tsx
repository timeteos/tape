import { useRef } from "react";
import { FlatList, Image, PixelRatio, Pressable, StyleSheet, Text, useWindowDimensions, View } from "react-native";
import Animated, { type SharedValue } from "react-native-reanimated";
import { TopInset } from "./CollapsingCatalog";
import { useCatalogListScroll, type ScrollMemory } from "./scrollMemory";
import Rail, { RAIL_WIDTH } from "./Rail";
import SharedIcon from "./SharedIcon";
import { CollectionBadge } from "./Downloads";
import { colors } from "./theme";
import { imageUri } from "@/src/tape/useAppSnapshot";
import type { AlbumDataDto, AlbumRowDto } from "@/src/tape/types";
import { isPlaceholder, useViewableRange, useWindowedRows } from "./useWindowedRows";

const GUTTER = 16;
const GRID_GAP = 12;

const COLUMNS = 2;
const LIST_PADDING_TOP = 14;
const LIST_PADDING_BOTTOM = 24;
/** Under a cover: the title's line (after 8) and the artist's (after 2). */
const TITLE_LINE = 18;
const ARTIST_LINE = 16;
const CAPTION_HEIGHT = 8 + TITLE_LINE + 2 + ARTIST_LINE;
/** Between two lines of albums. */
const ROW_GAP = 18;
const VIEWABILITY = { minimumViewTime: 200, itemVisiblePercentThreshold: 50 };

/**
 * The albums as a two-column grid of covers, with a placeholder for each
 * album not loaded. `onVisibleRangeChange` asks for the rows to load.
 */
export default function AlbumsList({
  albums,
  localOnly,
  onOpen,
  onLongPress,
  onVisibleRangeChange,
  scrollKey,
  scrollMemory,
  topInset,
  scrollY,
  onScrub,
}: {
  albums: AlbumDataDto;
  /** Whether only what is on this phone is listed: it changes the empty text, and the core starts the listing anew. */
  localOnly: boolean;
  onOpen: (album: AlbumRowDto) => void;
  onLongPress: (album: AlbumRowDto) => void;
  onVisibleRangeChange: (start: number, end: number) => void;
  /** The listing shown, and the offsets kept for the ones seen. */
  scrollKey: string;
  scrollMemory: ScrollMemory;
  /** What the top of the Library covers: the list starts under it. */
  topInset: number;
  /** Receives the list's scroll offset. */
  scrollY: SharedValue<number>;
  /** Told when the rail is being dragged. */
  onScrub: (scrubbing: boolean) => void;
}) {
  // The covers are on whole pixels, so that a line is as high as the offsets
  // computed for it say, however many there are.
  const width = PixelRatio.roundToNearestPixel(
    (useWindowDimensions().width - GUTTER - RAIL_WIDTH - GRID_GAP) / COLUMNS,
  );
  // A line is as high whatever its albums: the rail knows where a row is.
  const cell = { width, height: width + CAPTION_HEIGHT };
  const rowHeight = cell.height + ROW_GAP;
  const list = useRef<FlatList>(null);
  const { onLayout, scrollProps, railProps } = useCatalogListScroll({
    list,
    scrollKey,
    memory: scrollMemory,
    scrollY,
    topInset,
    contentTop: topInset + LIST_PADDING_TOP,
    rowHeight,
    columns: COLUMNS,
    bottom: LIST_PADDING_BOTTOM,
    total: albums.totalCount,
    onScrub,
  });
  const data = useWindowedRows(albums);
  const onViewableItemsChanged = useViewableRange(onVisibleRangeChange);
  // Every line is as high: the list knows where any line is, to scroll there at once.
  const getItemLayout = (_: unknown, index: number) => ({
    length: rowHeight,
    offset: topInset + LIST_PADDING_TOP + rowHeight * index,
    index,
  });
  return (
    <View style={styles.page} onLayout={onLayout}>
    <Animated.FlatList
      ref={list}
      {...scrollProps}
      getItemLayout={getItemLayout}
      data={data}
      ListHeaderComponent={<TopInset height={topInset} />}
      numColumns={COLUMNS}
      keyExtractor={(a) => (isPlaceholder(a) ? a.id : a.albumId)}
      onViewableItemsChanged={onViewableItemsChanged}
      viewabilityConfig={VIEWABILITY}
      contentContainerStyle={styles.list}
      columnWrapperStyle={styles.columns}
      renderItem={({ item: album }) =>
        isPlaceholder(album) ? (
          <View style={[styles.album, cell]}>
            <View style={styles.art} />
            <View style={[styles.skeleton, { width: "70%", marginTop: 12 }]} />
            <View style={[styles.skeleton, { width: "40%", marginTop: 8 }]} />
          </View>
        ) : (
        <Pressable
          accessibilityRole="button"
          accessibilityLabel={`Open ${album.albumTitle}`}
          onPress={() => onOpen(album)}
          onLongPress={() => onLongPress(album)}
          style={({ pressed }) => [styles.album, cell, pressed && styles.pressed]}
        >
          {album.artworkPath ? (
            <Image source={{ uri: imageUri(album.artworkPath) }} style={styles.art} />
          ) : (
            <View style={styles.art}>
              <SharedIcon name="music" size={28} color={colors.faint} />
            </View>
          )}
          <Text numberOfLines={1} style={styles.title}>
            {album.albumTitle}
          </Text>
          <View style={styles.meta}>
            <Text numberOfLines={1} style={styles.subtitle}>
              {album.artistName}
            </Text>
            <CollectionBadge files={album.files} />
          </View>
        </Pressable>
        )
      }
      ListEmptyComponent={<Text style={styles.empty}>{localOnly ? "Nothing on this phone yet." : "No albums match this selection."}</Text>}
    />
    <Rail rail={albums.rail} {...railProps} />
    </View>
  );
}

const styles = StyleSheet.create({
  page: { flex: 1 },
  // The rail has the room on the right.
  list: { paddingLeft: GUTTER, paddingRight: RAIL_WIDTH, paddingTop: LIST_PADDING_TOP, paddingBottom: LIST_PADDING_BOTTOM },
  columns: { gap: GRID_GAP },
  album: { marginBottom: ROW_GAP },
  art: {
    width: "100%",
    aspectRatio: 1,
    borderRadius: 6,
    backgroundColor: colors.surface,
    alignItems: "center",
    justifyContent: "center",
  },
  title: { color: colors.text, fontSize: 14, fontWeight: "500", lineHeight: TITLE_LINE, marginTop: 8 },
  meta: { flexDirection: "row", alignItems: "center", gap: 6, height: ARTIST_LINE, marginTop: 2 },
  subtitle: { color: colors.muted, fontSize: 12, lineHeight: ARTIST_LINE, flexShrink: 1 },
  empty: { color: colors.secondary, paddingVertical: 24, textAlign: "center" },
  skeleton: { height: 10, borderRadius: 5, backgroundColor: colors.surface },
  pressed: { opacity: 0.65 },
});
