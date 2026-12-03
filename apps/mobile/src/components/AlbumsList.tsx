import { useCallback, useRef } from "react";
import { View, type GestureResponderEvent } from "react-native";
import { Text } from "./Text";
import { FlashList, type FlashListRef } from "@shopify/flash-list";
import Animated, { type SharedValue } from "react-native-reanimated";
import { TopInset } from "./CollapsingCatalog";
import { useCatalogListScroll, type ScrollMemory } from "./scrollMemory";
import Rail, { railPadding } from "./Rail";
import { useRailSide } from "@/src/tape/useAppSnapshot";
import {
  CAPTION_HEIGHT,
  COVER_RADIUS,
  GRID_COLUMNS,
  GRID_GUTTER,
  GRID_ROW_GAP,
  useCoverWidth,
} from "./albumGrid";
import AlbumTile from "./AlbumTile";
import type { AlbumDataDto, AlbumRowDto } from "@/src/tape/types";
import {
  isPlaceholder,
  useViewableRange,
  useWindowedRows,
  type PlaceholderItem,
} from "./useWindowedRows";
import { makeStyles } from "./theme";
import type { PickItem } from "./pick";

type AlbumListItem = AlbumRowDto | PlaceholderItem;

const AnimatedFlashList = Animated.createAnimatedComponent(FlashList<AlbumListItem>);

/** An album as the Add music sheet marks it. */
export function albumPick(album: AlbumRowDto, artistId: string | null = null): PickItem {
  return {
    kind: "album",
    id: album.albumId,
    title: album.albumTitle,
    subtitle: album.artistName,
    artworkPath: album.artworkPath,
    artistId,
  };
}

const LIST_PADDING_TOP = 14;
const LIST_PADDING_BOTTOM = 24;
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
}: {
  albums: AlbumDataDto;
  /** Whether only what is on this phone is listed: it changes the empty text, and the core starts the listing anew. */
  localOnly: boolean;
  onOpen: (album: AlbumRowDto) => void;
  /** A long press: the album's menu opens where it was. */
  onLongPress: (album: AlbumRowDto, event: GestureResponderEvent) => void;
  onVisibleRangeChange: (start: number, end: number) => void;
  /** The listing shown, and the offsets kept for the ones seen. */
  scrollKey: string;
  scrollMemory: ScrollMemory;
  /** What the top of the Library covers: the list starts under it. */
  topInset: number;
  /** Receives the list's scroll offset. */
  scrollY: SharedValue<number>;
}) {
  const styles = useStyles();
  const railSide = useRailSide();
  const width = useCoverWidth();
  // A line is as high whatever its albums: the rail knows where a row is.
  const cell = { width, height: width + CAPTION_HEIGHT };
  const rowHeight = cell.height + GRID_ROW_GAP;
  const list = useRef<FlashListRef<AlbumListItem>>(null);
  const { onLayout, scrollProps, railProps } = useCatalogListScroll({
    list,
    scrollKey,
    memory: scrollMemory,
    scrollY,
    topInset,
    contentTop: topInset + LIST_PADDING_TOP,
    rowHeight,
    columns: GRID_COLUMNS,
    bottom: LIST_PADDING_BOTTOM,
    total: albums.totalCount,
  });
  const data = useWindowedRows(albums);
  const onViewableItemsChanged = useViewableRange(onVisibleRangeChange);
  const keyExtractor = useCallback((a: AlbumListItem) => (isPlaceholder(a) ? a.id : a.albumId), []);
  const getItemType = useCallback((a: AlbumListItem) => (isPlaceholder(a) ? "placeholder" : "album"), []);
  return (
    <View style={styles.page} onLayout={onLayout}>
    <AnimatedFlashList
      ref={list}
      {...scrollProps}
      data={data}
      drawDistance={rowHeight * 3}
      ListHeaderComponent={<TopInset height={topInset} />}
      numColumns={GRID_COLUMNS}
      keyExtractor={keyExtractor}
      getItemType={getItemType}
      onViewableItemsChanged={onViewableItemsChanged}
      viewabilityConfig={VIEWABILITY}
      contentContainerStyle={[styles.list, railPadding[railSide]]}
      renderItem={({ item: album, index }) => {
        const align = index % GRID_COLUMNS === 0 ? styles.colLeft : styles.colRight;
        return isPlaceholder(album) ? (
          <View style={[styles.album, cell, align]}>
            <View style={styles.art} />
            <View style={[styles.skeleton, { width: "70%", marginTop: 12 }]} />
            <View style={[styles.skeleton, { width: "40%", marginTop: 8 }]} />
          </View>
        ) : (
        <AlbumTile
          title={album.albumTitle}
          subtitle={album.artistName}
          artworkPath={album.artworkPath}
          files={album.files}
          style={[styles.album, cell, align]}
          pick={albumPick(album)}
          onPress={() => onOpen(album)}
          onLongPress={(event) => onLongPress(album, event)}
        />
        );
      }}
      ListEmptyComponent={<Text style={styles.empty}>{localOnly ? "Nothing on this phone yet." : "No albums match this selection."}</Text>}
    />
    <Rail rail={albums.rail} side={railSide} {...railProps} />
    </View>
  );
}

const useStyles = makeStyles((colors) => ({
  page: { flex: 1 },
  // The rail has the room on the right.
  list: { paddingHorizontal: GRID_GUTTER, paddingTop: LIST_PADDING_TOP, paddingBottom: LIST_PADDING_BOTTOM },
  colLeft: { alignSelf: "flex-start" },
  colRight: { alignSelf: "flex-end" },
  album: { marginBottom: GRID_ROW_GAP },
  art: {
    width: "100%",
    aspectRatio: 1,
    borderRadius: COVER_RADIUS,
    backgroundColor: colors.surface,
    alignItems: "center",
    justifyContent: "center",
  },
  empty: { color: colors.secondary, paddingVertical: 24, textAlign: "center" },
  skeleton: { height: 10, borderRadius: 5, backgroundColor: colors.surface },
}));
