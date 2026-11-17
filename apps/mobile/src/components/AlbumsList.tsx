import { useEffect, useRef } from "react";
import { FlatList, Image, Pressable, StyleSheet, Text, useWindowDimensions, View } from "react-native";
import SharedIcon from "./SharedIcon";
import { CollectionBadge } from "./Downloads";
import { colors } from "./theme";
import { imageUri } from "@/src/tape/useAppSnapshot";
import type { AlbumDataDto, AlbumRowDto } from "@/src/tape/types";
import { isPlaceholder, useViewableRange, useWindowedRows } from "./useWindowedRows";

const GUTTER = 16;
const GRID_GAP = 12;

const COLUMNS = 2;
const VIEWABILITY = { minimumViewTime: 200, itemVisiblePercentThreshold: 50 };

/**
 * The albums as a two-column grid of covers, with a placeholder for each
 * album not loaded. `onVisibleRangeChange` asks for the rows to load.
 */
export default function AlbumsList({
  albums,
  active,
  onOpen,
  onLongPress,
  onVisibleRangeChange,
}: {
  albums: AlbumDataDto;
  /** Whether this list is the one shown: it starts at the top then. */
  active: boolean;
  onOpen: (album: AlbumRowDto) => void;
  onLongPress: (album: AlbumRowDto) => void;
  onVisibleRangeChange: (start: number, end: number) => void;
}) {
  const width = (useWindowDimensions().width - 2 * GUTTER - GRID_GAP) / COLUMNS;
  // The core shows the first rows again when the listing is shown or sorted anew.
  const list = useRef<FlatList>(null);
  const { sortAttribute, sortAscending } = albums;
  useEffect(() => {
    if (active) list.current?.scrollToOffset({ offset: 0, animated: false });
  }, [active, sortAttribute, sortAscending]);
  const data = useWindowedRows(albums);
  const onViewableItemsChanged = useViewableRange(onVisibleRangeChange);
  return (
    <FlatList
      ref={list}
      data={data}
      numColumns={COLUMNS}
      keyExtractor={(a) => (isPlaceholder(a) ? a.id : a.albumId)}
      onViewableItemsChanged={onViewableItemsChanged}
      viewabilityConfig={VIEWABILITY}
      contentContainerStyle={styles.list}
      columnWrapperStyle={styles.columns}
      renderItem={({ item: album }) =>
        isPlaceholder(album) ? (
          <View style={[styles.album, { width }]}>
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
          style={({ pressed }) => [styles.album, { width }, pressed && styles.pressed]}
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
      ListEmptyComponent={<Text style={styles.empty}>No albums match this selection.</Text>}
    />
  );
}

const styles = StyleSheet.create({
  list: { paddingHorizontal: GUTTER, paddingTop: 14, paddingBottom: 24 },
  columns: { gap: GRID_GAP },
  album: { marginBottom: 18 },
  art: {
    width: "100%",
    aspectRatio: 1,
    borderRadius: 6,
    backgroundColor: colors.surface,
    alignItems: "center",
    justifyContent: "center",
  },
  title: { color: colors.text, fontSize: 14, fontWeight: "500", marginTop: 8 },
  meta: { flexDirection: "row", alignItems: "center", gap: 6, marginTop: 2 },
  subtitle: { color: colors.muted, fontSize: 12, flexShrink: 1 },
  empty: { color: colors.secondary, paddingVertical: 24, textAlign: "center" },
  skeleton: { height: 10, borderRadius: 5, backgroundColor: colors.surface },
  pressed: { opacity: 0.65 },
});
