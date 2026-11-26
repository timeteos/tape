import { Image } from "expo-image";
import { Pressable, View, type GestureResponderEvent, type StyleProp, type ViewStyle } from "react-native";

import { COVER_RADIUS, SUBTITLE_LINE, TITLE_LINE } from "./albumGrid";
import { CollectionBadge } from "./Downloads";
import SharedIcon from "./SharedIcon";
import { Text } from "./Text";
import { makeStyles, useColors } from "./theme";

import type { CollectionFilesDto } from "@/src/tape/types";
import { imageUri } from "@/src/tape/useAppSnapshot";

/**
 * An album in a grid of covers: its cover, its title, a second line (the
 * artist, or its tracks) and how much of it is on this phone. A tap opens
 * it, a long press its menu. Its grid gives it its size.
 */
export default function AlbumTile({
  title,
  subtitle,
  artworkPath,
  files,
  style,
  onPress,
  onLongPress,
}: {
  title: string;
  subtitle: string;
  artworkPath: string | null;
  files: CollectionFilesDto;
  style: StyleProp<ViewStyle>;
  onPress: () => void;
  onLongPress: (event: GestureResponderEvent) => void;
}) {
  const colors = useColors();
  const styles = useStyles();
  return (
    <Pressable
      accessibilityRole="button"
      accessibilityLabel={`Open ${title}`}
      onPress={onPress}
      onLongPress={onLongPress}
      style={({ pressed }) => [style, pressed && styles.pressed]}
    >
      {artworkPath ? (
        <Image source={{ uri: imageUri(artworkPath) }} transition={120} style={styles.cover} />
      ) : (
        <View style={styles.cover}>
          <SharedIcon name="music" size={28} color={colors.faint} />
        </View>
      )}
      <Text numberOfLines={1} style={styles.title}>{title || "Unknown album"}</Text>
      <View style={styles.meta}>
        <Text numberOfLines={1} style={styles.subtitle}>{subtitle}</Text>
        <CollectionBadge files={files} />
      </View>
    </Pressable>
  );
}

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
  meta: { flexDirection: "row", alignItems: "center", gap: 6, height: SUBTITLE_LINE, marginTop: 2 },
  subtitle: { color: colors.muted, fontSize: 12, lineHeight: SUBTITLE_LINE, flexShrink: 1 },
  pressed: { opacity: 0.6 },
}));
