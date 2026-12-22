import React from "react";
import { Image } from "expo-image";
import { Pressable, View, type GestureResponderEvent, type StyleProp, type ViewStyle } from "react-native";

import { COVER_RADIUS, SUBTITLE_LINE, TITLE_LINE } from "./albumGrid";
import { CollectionBadge } from "./Downloads";
import SharedIcon from "./SharedIcon";
import { Text } from "./Text";
import { makeStyles, useColors } from "./theme";
import { PickButton, usePickAction, usePicking, type PickItem } from "./pick";

import type { ArtworkDto, CollectionFilesDto } from "@/src/tape/types";
import { artworkUri } from "@/src/tape/artwork";

/**
 * An album in a grid of covers: its cover, its title, a second line (the
 * artist, or its tracks) and how much of it is on this phone. A tap opens
 * it, a long press its menu. Its grid gives it its size. In the Add music
 * sheet, a ⊕ on its cover marks it, and a long press does nothing.
 */
const AlbumTile = React.memo(function AlbumTile({
  albumId, count, total,
  title,
  subtitle,
  year,
  artwork,
  size,
  files,
  style,
  pick,
  onPress,
  onLongPress,
}: {
  albumId: string;
  count?: number;
  total?: number;
  title: string;
  subtitle: string;
  year?: number | null;
  artwork: ArtworkDto | null;
  /** The cover's width, in dp. */
  size: number;
  files: CollectionFilesDto;
  style: StyleProp<ViewStyle>;
  /** What the Add music sheet marks of it. */
  pick: PickItem;
  onPress: () => void;
  onLongPress: (event: GestureResponderEvent) => void;
}) {
  const colors = useColors();
  const styles = useStyles();
  const picking = usePicking() != null;
  const pickAction = usePickAction(pick);
  const uri = artworkUri(artwork, size);
  return (
    <Pressable
      {...pickAction}
      accessibilityRole="button"
      accessibilityLabel={`Open ${title}`}
      onPress={onPress}
      onLongPress={picking ? undefined : onLongPress}
      style={({ pressed }) => [style, pressed && styles.pressed]}
    >
      <View>
        {uri ? (
          <Image source={{ uri }} transition={0} style={styles.cover} />
        ) : (
          <View style={styles.cover}>
            <SharedIcon name="waveform" size={28} color={colors.faint} />
          </View>
        )}
        {picking ? (
          <View style={styles.pick}>
            <PickButton item={pick} onMedia />
          </View>
        ) : null}
      </View>
      <Text numberOfLines={1} style={styles.title}>{title || "Unknown album"}</Text>
      <View style={styles.meta}>
        <View style={styles.metaLeft}>
          <Text numberOfLines={1} style={styles.subtitle}>{subtitle}</Text>
          <CollectionBadge album={albumId} count={count} total={total} files={files} />
        </View>
        {year != null ? <Text style={styles.year}>{year}</Text> : null}
      </View>
    </Pressable>
  );
});

export default AlbumTile;

const useStyles = makeStyles((colors) => ({
  cover: {
    width: "100%",
    aspectRatio: 1,
    borderRadius: COVER_RADIUS,
    backgroundColor: colors.surface,
    alignItems: "center",
    justifyContent: "center",
  },
  title: { color: colors.text, fontSize: 14, fontWeight: "500", lineHeight: TITLE_LINE, marginTop: 8 },
  meta: { flexDirection: "row", alignItems: "center", justifyContent: "space-between", gap: 6, height: SUBTITLE_LINE, marginTop: 2 },
  metaLeft: { flex: 1, minWidth: 0, flexDirection: "row", alignItems: "center", gap: 6 },
  subtitle: { color: colors.muted, fontSize: 12, lineHeight: SUBTITLE_LINE, flexShrink: 1 },
  year: { color: colors.muted, fontSize: 12, lineHeight: SUBTITLE_LINE, fontVariant: ["tabular-nums"] },
  pick: { bottom: 8, position: "absolute", right: 8 },
  pressed: { opacity: 0.6 },
}));
