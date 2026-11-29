import { useRouter } from "expo-router";
import { Image, Pressable, View } from "react-native";
import { Text } from "./Text";

import { act } from "@/src/components/Downloads";
import { tapeMobileClient } from "@/src/tape/client";
import { usePlayerPosition } from "@/src/tape/usePlayerPosition";
import { imageUri, useApp } from "@/src/tape/useAppSnapshot";
import SharedIcon from "./SharedIcon";
import { makeStyles, useColors } from "./theme";

/**
 * The player, above the tab bar of every tab. Its buttons drive playback; a
 * tap anywhere else opens the Now playing screen.
 */
export default function PlayerBar() {
  const colors = useColors();
  const styles = useStyles();
  const router = useRouter();
  const player = useApp()?.player ?? null;
  const position = usePlayerPosition(player, 500);

  if (player == null || player.trackId == null) {
    return null;
  }

  const progress =
    player.durationMs != null && player.durationMs > 0
      ? Math.max(0, Math.min(1, position / player.durationMs))
      : 0;
  const subtitle = [player.artist, player.album].filter(Boolean).join(" · ");

  return (
    <View style={styles.player}>
      <View style={styles.progressTrack}>
        <View style={[styles.progressFill, { width: `${progress * 100}%` }]} />
      </View>
      <View style={styles.playerBar}>
        <Pressable
          accessibilityRole="button"
          accessibilityLabel={`Now playing: ${player.title}. Open the player`}
          onPress={() => router.navigate("/now-playing")}
          style={({ pressed }) => [styles.open, pressed && styles.pressed]}
        >
          {player.artworkPath ? (
            <Image
              source={{ uri: imageUri(player.artworkPath) }}
              style={styles.artwork}
            />
          ) : (
            <View style={styles.artwork}>
              <SharedIcon name="waveform" size={20} color={colors.faint} />
            </View>
          )}
          <View style={styles.playerText}>
            <Text numberOfLines={1} style={styles.playerTitle}>
              {player.title}
            </Text>
            <Text numberOfLines={1} style={styles.playerSubtitle}>
              {subtitle}
            </Text>
          </View>
        </Pressable>
        <Pressable
          accessibilityRole="button"
          accessibilityLabel="Previous track"
          onPress={() => act(() => tapeMobileClient.previousTrack())}
          style={({ pressed }) => [
            styles.playerButton,
            pressed && styles.pressed,
          ]}
        >
          <SharedIcon name="previous" size={18} color={colors.secondary} />
        </Pressable>
        <Pressable
          accessibilityRole="button"
          accessibilityLabel={player.status === "playing" ? "Pause" : "Play"}
          onPress={() => act(() => tapeMobileClient.togglePlayback())}
          style={({ pressed }) => [
            styles.playerButton,
            pressed && styles.pressed,
          ]}
        >
          <View style={styles.toggle}>
            <SharedIcon
              name={player.status === "playing" ? "pause" : "play"}
              size={18}
              color={colors.background}
            />
          </View>
        </Pressable>
        <Pressable
          accessibilityRole="button"
          accessibilityLabel="Next track"
          onPress={() => act(() => tapeMobileClient.nextTrack())}
          style={({ pressed }) => [
            styles.playerButton,
            pressed && styles.pressed,
          ]}
        >
          <SharedIcon name="next" size={18} color={colors.secondary} />
        </Pressable>
      </View>
    </View>
  );
}

const useStyles = makeStyles((colors) => ({
  player: { backgroundColor: colors.surface },
  progressTrack: { backgroundColor: colors.line, height: 2 },
  progressFill: { backgroundColor: colors.accent, height: 2 },
  playerBar: {
    flexDirection: "row",
    alignItems: "center",
    gap: 4,
    paddingLeft: 10,
    paddingRight: 6,
    height: 64,
  },
  open: {
    flex: 1,
    minWidth: 0,
    flexDirection: "row",
    alignItems: "center",
    height: 64,
  },
  artwork: {
    width: 44,
    height: 44,
    borderRadius: 4,
    backgroundColor: colors.raised,
    alignItems: "center",
    justifyContent: "center",
  },
  playerText: { flex: 1, minWidth: 0, marginLeft: 8, gap: 2 },
  playerTitle: { color: colors.text, fontSize: 14, fontWeight: "600" },
  playerSubtitle: { color: colors.muted, fontSize: 12 },
  playerButton: {
    width: 44,
    height: 48,
    alignItems: "center",
    justifyContent: "center",
  },
  toggle: {
    width: 38,
    height: 38,
    borderRadius: 19,
    backgroundColor: colors.text,
    alignItems: "center",
    justifyContent: "center",
  },
  pressed: { opacity: 0.6 },
}));
