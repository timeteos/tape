import { useEffect, useState } from "react";
import { Image, Pressable, StyleSheet, Text, View } from "react-native";
import SharedIcon from "./SharedIcon";
import { colors } from "./theme";
import { imageUri } from "@/src/tape/useAppSnapshot";
import type { PlayerDto } from "@/src/tape/types";

export default function PlayerBar({
  player,
  onTogglePlayback,
  onNext,
  onPrevious,
}: {
  onNext: () => void;
  onPrevious: () => void;
  player: PlayerDto | null;
  onTogglePlayback: () => void;
}) {
  const [, setTick] = useState(0);
  const moving = player != null && player.positionMoving;
  useEffect(() => {
    if (!moving) {
      return;
    }
    const timer = setInterval(() => setTick((tick) => tick + 1), 500);
    return () => clearInterval(timer);
  }, [moving, player?.trackId]);

  if (player == null || player.trackId == null) {
    return null;
  }

  const progress = progressRatio(player);
  const subtitle = [player.artist, player.album].filter(Boolean).join(" · ");

  return (
    <View style={styles.player}>
      <View style={styles.progressTrack}>
        <View style={[styles.progressFill, { width: `${progress * 100}%` }]} />
      </View>
      <View style={styles.playerBar}>
        {player.artworkPath ? (
          <Image
            source={{ uri: imageUri(player.artworkPath) }}
            style={styles.artwork}
          />
        ) : (
          <View style={styles.artwork}>
            <SharedIcon name="music" size={20} color={colors.faint} />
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
        <Pressable
          accessibilityRole="button"
          accessibilityLabel="Previous track"
          onPress={onPrevious}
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
          onPress={onTogglePlayback}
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
          onPress={onNext}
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

function positionNow(player: PlayerDto) {
  if (player.positionMoving) {
    return player.positionMs + Math.max(0, Date.now() - player.positionAtMs);
  }
  return player.positionMs;
}

function progressRatio(player: PlayerDto) {
  if (player.durationMs == null || player.durationMs <= 0) {
    return 0;
  }

  return Math.max(0, Math.min(1, positionNow(player) / player.durationMs));
}

const styles = StyleSheet.create({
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
});
