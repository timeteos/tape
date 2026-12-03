import React, { useCallback, useRef } from "react";
import { Pressable, View, type GestureResponderEvent } from "react-native";
import { Text } from "./Text";
import { FlashList, type FlashListRef } from "@shopify/flash-list";
import Animated, { type SharedValue } from "react-native-reanimated";
import { TopInset } from "./CollapsingCatalog";
import { useCatalogListScroll, type ScrollMemory } from "./scrollMemory";
import Rail, { railPadding } from "./Rail";
import { useRailSide } from "@/src/tape/useAppSnapshot";
import SharedIcon from "./SharedIcon";
import { CollectionBadge } from "./Downloads";
import { plural } from "@/src/tape/format";
import type { ArtistDataDto, ArtistRowDto, RailSideDto } from "@/src/tape/types";
import {
  isPlaceholder,
  useViewableRange,
  useWindowedRows,
  type PlaceholderItem,
} from "./useWindowedRows";
import { makeStyles, useColors } from "./theme";
import { PickSlot, usePickAction, usePicking, type PickItem } from "./pick";

type ArtistListItem = ArtistRowDto | PlaceholderItem;

const AnimatedFlashList = Animated.createAnimatedComponent(FlashList<ArtistListItem>);

/** An artist as the Add music sheet marks it. */
export function artistPick(artist: ArtistRowDto): PickItem {
  return {
    kind: "artist",
    id: artist.artistId,
    title: artist.artistName,
    subtitle: plural(artist.albumCount, "album"),
    artworkPath: null,
  };
}

/** An artist's row: fixed, so that the rail knows where a row is. */
const ARTIST_HEIGHT = 64;
const LIST_PADDING_TOP = 6;
const LIST_PADDING_BOTTOM = 24;
const VIEWABILITY = { minimumViewTime: 200, itemVisiblePercentThreshold: 50 };

/**
 * The artists, one row each, with a placeholder for each artist not loaded.
 * `onVisibleRangeChange` asks for the rows to load.
 */
export default function ArtistsList({
  artists,
  localOnly,
  onOpen,
  onLongPress,
  onVisibleRangeChange,
  scrollKey,
  scrollMemory,
  topInset,
  scrollY,
}: {
  artists: ArtistDataDto;
  /** Whether only what is on this phone is listed: it changes the empty text, and the core starts the listing anew. */
  localOnly: boolean;
  onOpen: (artist: ArtistRowDto) => void;
  /** A long press: the artist's menu opens where it was. */
  onLongPress: (artist: ArtistRowDto, event: GestureResponderEvent) => void;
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
  const list = useRef<FlashListRef<ArtistListItem>>(null);
  const { onLayout, scrollProps, railProps } = useCatalogListScroll({
    list,
    scrollKey,
    memory: scrollMemory,
    scrollY,
    topInset,
    contentTop: topInset + LIST_PADDING_TOP,
    rowHeight: ARTIST_HEIGHT,
    columns: 1,
    bottom: LIST_PADDING_BOTTOM,
    total: artists.totalCount,
  });
  const data = useWindowedRows(artists);
  const onViewableItemsChanged = useViewableRange(onVisibleRangeChange);
  const keyExtractor = useCallback((a: ArtistListItem) => (isPlaceholder(a) ? a.id : a.artistId), []);
  const getItemType = useCallback((a: ArtistListItem) => (isPlaceholder(a) ? "placeholder" : "artist"), []);
  return (
    <View style={styles.page} onLayout={onLayout}>
    <AnimatedFlashList
      ref={list}
      {...scrollProps}
      data={data}
      drawDistance={ARTIST_HEIGHT * 4}
      ListHeaderComponent={<TopInset height={topInset} />}
      keyExtractor={keyExtractor}
      getItemType={getItemType}
      onViewableItemsChanged={onViewableItemsChanged}
      viewabilityConfig={VIEWABILITY}
      contentContainerStyle={styles.list}
      renderItem={({ item: artist }) =>
        isPlaceholder(artist) ? (
          <View style={[styles.artist, railPadding[railSide]]}>
            <View style={styles.avatar} />
            <View style={styles.info}>
              <View style={styles.skeleton} />
            </View>
          </View>
        ) : (
        <ArtistRow artist={artist} railSide={railSide} onOpen={onOpen} onLongPress={onLongPress} />
        )
      }
      ListEmptyComponent={<Text style={styles.empty}>{localOnly ? "Nothing on this phone yet." : "No artists match this selection."}</Text>}
    />
    <Rail rail={artists.rail} side={railSide} {...railProps} />
    </View>
  );
}

/** An artist's row: a tap opens it, a long press its menu; picking, a ⊕ marks it. */
const ArtistRow = React.memo(function ArtistRow({
  artist,
  railSide,
  onOpen,
  onLongPress,
}: {
  artist: ArtistRowDto;
  railSide: RailSideDto;
  onOpen: (artist: ArtistRowDto) => void;
  onLongPress: (artist: ArtistRowDto, event: GestureResponderEvent) => void;
}) {
  const colors = useColors();
  const styles = useStyles();
  const picking = usePicking() != null;
  const pick = artistPick(artist);
  const pickAction = usePickAction(pick);
  return (
    <Pressable
      {...pickAction}
      accessibilityRole="button"
      accessibilityLabel={`Open ${artist.artistName}`}
      onPress={() => onOpen(artist)}
      onLongPress={picking ? undefined : (event) => onLongPress(artist, event)}
      style={({ pressed }) => [styles.artist, railPadding[railSide], pressed && styles.pressed]}
    >
      <View style={styles.avatar}>
        <SharedIcon name="person" size={20} color={colors.muted} />
      </View>
      <View style={styles.info}>
        <Text numberOfLines={1} style={styles.name}>
          {artist.artistName || "Unknown artist"}
        </Text>
        <View style={styles.meta}>
          <Text numberOfLines={1} style={styles.subtitle}>
            {plural(artist.files.tracks, "song")}
          </Text>
          <CollectionBadge files={artist.files} />
        </View>
      </View>
      {picking ? <PickSlot item={pick} /> : null}
    </Pressable>
  );
});

const useStyles = makeStyles((colors) => ({
  page: { flex: 1 },
  list: { paddingTop: LIST_PADDING_TOP, paddingBottom: LIST_PADDING_BOTTOM },
  artist: {
    flexDirection: "row",
    alignItems: "center",
    gap: 14,
    height: ARTIST_HEIGHT,
    paddingHorizontal: 16,
  },
  avatar: {
    width: 44,
    height: 44,
    borderRadius: 22,
    backgroundColor: colors.surface,
    alignItems: "center",
    justifyContent: "center",
  },
  info: { flex: 1, minWidth: 0 },
  name: { color: colors.text, fontSize: 15, fontWeight: "500" },
  meta: { flexDirection: "row", alignItems: "center", gap: 6, marginTop: 2 },
  subtitle: { color: colors.muted, fontSize: 12, flexShrink: 1 },
  empty: { color: colors.secondary, paddingVertical: 24, textAlign: "center" },
  skeleton: { height: 10, width: "50%", borderRadius: 5, backgroundColor: colors.surface },
  pressed: { opacity: 0.65 },
}));
