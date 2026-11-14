import { FlatList, Pressable, StyleSheet, Text, View } from "react-native";
import SharedIcon from "./SharedIcon";
import { CollectionBadge } from "./Downloads";
import { colors } from "./theme";
import { plural } from "@/src/tape/format";
import type { ArtistRowDto } from "@/src/tape/types";

/** The artists, one row each. */
export default function ArtistsList({
  artists,
  onOpen,
  onLongPress,
}: {
  artists: ArtistRowDto[];
  onOpen: (artist: ArtistRowDto) => void;
  onLongPress: (artist: ArtistRowDto) => void;
}) {
  return (
    <FlatList
      data={artists}
      keyExtractor={(a) => a.artistId}
      contentContainerStyle={styles.list}
      renderItem={({ item: artist }) => (
        <Pressable
          accessibilityRole="button"
          accessibilityLabel={`Open ${artist.artistName}`}
          onPress={() => onOpen(artist)}
          onLongPress={() => onLongPress(artist)}
          style={({ pressed }) => [styles.artist, pressed && styles.pressed]}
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
        </Pressable>
      )}
      ListEmptyComponent={<Text style={styles.empty}>No artists match this selection.</Text>}
    />
  );
}

const styles = StyleSheet.create({
  list: { paddingTop: 6, paddingBottom: 24 },
  artist: {
    flexDirection: "row",
    alignItems: "center",
    gap: 14,
    minHeight: 64,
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
  pressed: { opacity: 0.65 },
});
