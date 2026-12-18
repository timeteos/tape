import PlayerPicker from "./PlayerPicker";
import { useRouter } from "expo-router";
import { useRef, type ComponentRef } from "react";
import { Image, Pressable, StyleSheet, View } from "react-native";
import Svg, { Circle } from "react-native-svg";
import { Text } from "./Text";

import { act } from "@/src/components/Downloads";
import { tapeMobileClient } from "@/src/tape/client";
import { usePlayerPosition } from "@/src/tape/usePlayerPosition";
import { artworkUri } from "@/src/tape/artwork";
import type { AppDto, PlayerDto } from "@/src/tape/types";
import { useApp } from "@/src/tape/useAppSnapshot";
import SharedIcon from "./SharedIcon";
import { makeStyles, useColors } from "./theme";

/** The bar's cover, in dp: full mini-player height; the player opens from it (`NowPlaying`). */
export const PLAYER_BAR_ARTWORK_SIZE = 64;

/** A view's place in the window, in px. */
export type WindowRect = { x: number; y: number; width: number; height: number };

/**
 * Where the player above the tab bar was when it opened Now playing: the
 * bar and its artwork. Now playing grows out of it, and shrinks back into it.
 */
export type PlayerBarFrame = { bar: WindowRect; artwork: WindowRect };

/**
 * The player, above the tab bar of every tab. Its buttons drive playback; a
 * tap anywhere else opens the Now playing screen, which grows out of it.
 * `inert` draws it for Now playing to fade out as it grows: no button works.
 */
export default function PlayerBar({ inert = false }: { inert?: boolean }) {
  const app = useApp();
  const player = app?.player;
  // Idle on this device, the bar shows nothing, even with peers: a new user
  // starts from their own library. A selected remote keeps its control, the
  // way back. Playback starting while the sheet is open must not unmount it.
  return (
    <>
      {!inert && <PlayerPicker idle hidden={player?.trackId != null || !app?.remote.device} />}
      {app && player?.trackId != null && <ActiveBar app={app} player={player} inert={inert} />}
    </>
  );
}

function ActiveBar({ app, player, inert }: { app: AppDto; player: PlayerDto; inert: boolean }) {
  const colors = useColors();
  const styles = useStyles();
  const router = useRouter();
  const target = app.libraryInfo.devices.find(d => d.id === app.remote.device);
  const position = usePlayerPosition(player, 500);
  const bar = useRef<ComponentRef<typeof View>>(null);
  const artwork = useRef<ComponentRef<typeof View>>(null);
  // Now playing grows from where the bar and its artwork are: they go with
  // the navigation, for the screen this tap opens and no other.
  const open = () => {
    bar.current?.measureInWindow((x, y, width, height) => {
      artwork.current?.measureInWindow((ax, ay, aw, ah) => {
        const from: PlayerBarFrame = {
          bar: { x, y, width, height },
          artwork: { x: ax, y: ay, width: aw, height: ah },
        };
        router.navigate({ pathname: "/now-playing", params: { from: JSON.stringify(from) } });
      });
    });
  };

  const progress =
    player.durationMs != null && player.durationMs > 0
      ? Math.max(0, Math.min(1, position / player.durationMs))
      : 0;
  const isRemote = app.remote.device != null;
  const remoteName = target?.name ?? "Remote player";
  const trackMeta = [player.artist, player.album].filter(Boolean).join(" · ");
  const barCover = artworkUri(player.artwork, PLAYER_BAR_ARTWORK_SIZE);

  return (
    <View
      ref={bar}
      style={[styles.player, isRemote && styles.playerRemote]}
      pointerEvents={inert ? "none" : "auto"}
      accessibilityElementsHidden={inert}
      importantForAccessibility={inert ? "no-hide-descendants" : "auto"}
    >
      <View style={styles.playerBar}>
        <Pressable
          accessibilityRole="button"
          accessibilityLabel={`Now playing${isRemote ? ` on ${remoteName}` : ""}: ${player.title}. Open the player`}
          onPress={open}
          style={({ pressed }) => [styles.open, pressed && styles.pressed]}
        >
          <View ref={artwork} collapsable={false}>
            {barCover ? (
              <Image
                source={{ uri: barCover }}
                style={styles.artwork}
              />
            ) : (
              <View style={styles.artwork}>
                <SharedIcon name="waveform" size={24} color={colors.faint} />
              </View>
            )}
          </View>
          <View style={styles.playerText}>
            <Text numberOfLines={1} style={styles.playerTitle}>
              {player.title}
            </Text>
            <Text numberOfLines={1} style={styles.playerSubtitle}>
              {isRemote ? (
                <>
                  <Text style={styles.remoteDevice}>
                    {remoteName}
                    {app?.remote.connected === false ? " · Disconnected" : ""}
                  </Text>
                  {trackMeta ? ` · ${trackMeta}` : ""}
                </>
              ) : (
                trackMeta
              )}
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
          accessibilityLabel={player.positionMoving ? "Pause" : "Play"}
          onPress={() => act(() => tapeMobileClient.togglePlayback())}
          style={({ pressed }) => [
            styles.playerButton,
            pressed && styles.pressed,
          ]}
        >
          <View style={styles.toggle}>
            <ProgressRing progress={progress} />
            <SharedIcon
              name={player.positionMoving ? "pause" : "play"}
              size={18}
              color={colors.text}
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

/** The play/pause button's rim, in dp: its diameter and its line. */
const RING_SIZE = 40;
const RING_WIDTH = 2.5;

/**
 * The track's progress, as a ring around the play/pause button: a full grey
 * circle, and over it an accent arc clockwise from 12 o'clock. No arc while
 * the track's length is unknown.
 */
function ProgressRing({ progress }: { progress: number }) {
  const colors = useColors();
  const styles = useStyles();
  const center = RING_SIZE / 2;
  const radius = (RING_SIZE - RING_WIDTH) / 2;
  const circumference = 2 * Math.PI * radius;
  return (
    <Svg width={RING_SIZE} height={RING_SIZE} style={styles.ring}>
      <Circle cx={center} cy={center} r={radius} fill="none" stroke={colors.lineStrong} strokeWidth={RING_WIDTH} />
      {progress > 0 && (
        <Circle
          cx={center}
          cy={center}
          r={radius}
          fill="none"
          stroke={colors.accent}
          strokeWidth={RING_WIDTH}
          strokeLinecap="round"
          strokeDasharray={circumference}
          strokeDashoffset={circumference * (1 - progress)}
          transform={`rotate(-90 ${center} ${center})`}
        />
      )}
    </Svg>
  );
}

const useStyles = makeStyles((colors) => ({
  player: {
    backgroundColor: colors.surface,
    borderTopColor: colors.line,
    borderTopWidth: StyleSheet.hairlineWidth,
  },
  playerRemote: { backgroundColor: colors.accentSurface },
  playerBar: {
    flexDirection: "row",
    alignItems: "center",
    gap: 4,
    paddingLeft: 0,
    paddingRight: 6,
    height: PLAYER_BAR_ARTWORK_SIZE,
  },
  open: {
    flex: 1,
    minWidth: 0,
    flexDirection: "row",
    alignItems: "center",
    height: PLAYER_BAR_ARTWORK_SIZE,
  },
  artwork: {
    width: PLAYER_BAR_ARTWORK_SIZE,
    height: PLAYER_BAR_ARTWORK_SIZE,
    backgroundColor: colors.raised,
    alignItems: "center",
    justifyContent: "center",
  },
  playerText: { flex: 1, minWidth: 0, marginLeft: 12, gap: 2 },
  playerTitle: { color: colors.text, fontSize: 14, fontWeight: "600" },
  playerSubtitle: { color: colors.muted, fontSize: 12 },
  remoteDevice: { color: colors.accent, fontWeight: "600" },
  playerButton: {
    width: 44,
    height: 48,
    alignItems: "center",
    justifyContent: "center",
  },
  toggle: {
    width: RING_SIZE,
    height: RING_SIZE,
    alignItems: "center",
    justifyContent: "center",
  },
  ring: { position: "absolute", top: 0, left: 0 },
  pressed: { opacity: 0.6 },
}));
