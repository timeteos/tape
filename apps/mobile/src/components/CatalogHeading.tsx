import type { ReactNode } from "react";
import { Alert, Image, Pressable, StyleSheet, Text, View } from "react-native";
import { GUTTER } from "./ScreenHeader";
import { colors } from "./theme";
import { imageUri } from "@/src/tape/useAppSnapshot";

/** The height of the heading: the same on every view that lists tracks. */
export const HEADING_HEIGHT = 64;
const ARTWORK = 56;

/**
 * What a view of tracks is, under the screen's header that names it: an
 * album's or a tag's picture, its counts, a tag's description. Its height is
 * fixed, so the Play bar under it never moves: its lines have fixed heights
 * and do not grow with the system text size, and a description too long for
 * its line opens whole on a tap.
 */
export default function CatalogHeading({
  subtitle,
  description,
  artworkPath,
  trailing,
}: {
  subtitle: string;
  description?: string | null;
  /** The picture: `undefined` has none, `null` an empty frame (no artwork yet). */
  artworkPath?: string | null;
  trailing?: ReactNode;
}) {
  return (
    <View style={styles.heading}>
      {artworkPath !== undefined &&
        (artworkPath ? (
          <Image source={{ uri: imageUri(artworkPath) }} style={styles.artwork} />
        ) : (
          <View style={styles.artwork} />
        ))}
      <View style={styles.text}>
        <Text maxFontSizeMultiplier={1} numberOfLines={1} style={styles.subtitle}>
          {subtitle}
        </Text>
        {description ? (
          <Pressable
            accessibilityRole="button"
            accessibilityLabel={`Description: ${description}`}
            accessibilityHint="Shows the whole description"
            onPress={() => Alert.alert("Description", description)}
          >
            <Text maxFontSizeMultiplier={1} numberOfLines={1} style={styles.description}>
              {description}
            </Text>
          </Pressable>
        ) : null}
      </View>
      {trailing}
    </View>
  );
}

const styles = StyleSheet.create({
  heading: {
    alignItems: "center",
    flexDirection: "row",
    gap: 12,
    height: HEADING_HEIGHT,
    overflow: "hidden",
    paddingHorizontal: GUTTER,
  },
  artwork: {
    backgroundColor: colors.raised,
    borderRadius: 8,
    height: ARTWORK,
    width: ARTWORK,
  },
  text: { flex: 1, gap: 2, minWidth: 0 },
  subtitle: { color: colors.muted, fontSize: 13, lineHeight: 17 },
  description: { color: colors.secondary, fontSize: 14, lineHeight: 19 },
});
