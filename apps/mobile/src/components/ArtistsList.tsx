import { useEffect, useRef } from "react";
import { FlatList, Pressable, StyleSheet, Text, View } from "react-native";
import SharedIcon from "./SharedIcon";
import { CollectionBadge } from "./Downloads";
import { colors } from "./theme";
import { plural } from "@/src/tape/format";
import type { ArtistDataDto, ArtistRowDto } from "@/src/tape/types";
import { isPlaceholder, useViewableRange, useWindowedRows } from "./useWindowedRows";

const VIEWABILITY = { minimumViewTime: 200, itemVisiblePercentThreshold: 50 };

/**
 * The artists, one row each, with a placeholder for each artist not loaded.
 * `onVisibleRangeChange` asks for the rows to load.
 */
export default function ArtistsList({
  artists,
  active,
  onOpen,
  onLongPress,
  onVisibleRangeChange,
}: {
  artists: ArtistDataDto;
  /** Whether this list is the one shown: it starts at the top then. */
  active: boolean;
  onOpen: (artist: ArtistRowDto) => void;
  onLongPress: (artist: ArtistRowDto) => void;
  onVisibleRangeChange: (start: number, end: number) => void;
}) {
  // The core shows the first rows again when the listing is shown anew.
  const list = useRef<FlatList>(null);
  useEffect(() => {
    if (active) list.current?.scrollToOffset({ offset: 0, animated: false });
  }, [active]);
  const data = useWindowedRows(artists);
  const onViewableItemsChanged = useViewableRange(onVisibleRangeChange);
  return (
    <FlatList
      ref={list}
      data={data}
      keyExtractor={(a) => (isPlaceholder(a) ? a.id : a.artistId)}
      onViewableItemsChanged={onViewableItemsChanged}
      viewabilityConfig={VIEWABILITY}
      contentContainerStyle={styles.list}
      renderItem={({ item: artist }) =>
        isPlaceholder(artist) ? (
          <View style={styles.artist}>
            <View style={styles.avatar} />
            <View style={styles.info}>
              <View style={styles.skeleton} />
            </View>
          </View>
        ) : (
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
        )
      }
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
  skeleton: { height: 10, width: "50%", borderRadius: 5, backgroundColor: colors.surface },
  pressed: { opacity: 0.65 },
});
