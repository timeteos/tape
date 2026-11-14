import { FlatList, Image, Pressable, StyleSheet, Text, useWindowDimensions, View } from "react-native";
import SharedIcon from "./SharedIcon";
import { CollectionBadge } from "./Downloads";
import { colors } from "./theme";
import { imageUri } from "@/src/tape/useAppSnapshot";
import type { AlbumRowDto } from "@/src/tape/types";

const GUTTER = 16;
const GRID_GAP = 12;

/** The albums as a two-column grid of covers. */
export default function AlbumsList({
  albums,
  onOpen,
  onLongPress,
}: {
  albums: AlbumRowDto[];
  onOpen: (album: AlbumRowDto) => void;
  onLongPress: (album: AlbumRowDto) => void;
}) {
  const width = (useWindowDimensions().width - 2 * GUTTER - GRID_GAP) / 2;
  return (
    <FlatList
      data={albums}
      numColumns={2}
      keyExtractor={(a) => a.albumId ?? a.albumTitle}
      contentContainerStyle={styles.list}
      columnWrapperStyle={styles.columns}
      renderItem={({ item: album }) => (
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
            {album.albumTitle || "Unknown album"}
          </Text>
          <View style={styles.meta}>
            <Text numberOfLines={1} style={styles.subtitle}>
              {album.artistName || "Unknown artist"}
            </Text>
            <CollectionBadge files={album.files} />
          </View>
        </Pressable>
      )}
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
  pressed: { opacity: 0.65 },
});
