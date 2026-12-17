import PlayerPicker from "./PlayerPicker";
import { useState } from "react";
import { Pressable, View } from "react-native";

import { act } from "@/src/components/Downloads";
import { tapeMobileClient } from "@/src/tape/client";
import type { PlayerDto } from "@/src/tape/types";
import { CatalogMenu, menuAt, type MenuTarget } from "./CatalogMenu";
import type { OpenPage } from "@/src/navigation/routes";
import Fade from "./Fade";
import SharedIcon from "./SharedIcon";
import { makeStyles, useColors } from "./theme";

/**
 * The player's buttons at the bottom of Now playing and of the Tracklist, in
 * two rows: previous, play or pause and next; under them the track's tags,
 * the audio output and the tracklist. On the Tracklist that last one is lit,
 * and goes back to Now playing. Both pages give it the same bottom edge, so
 * the buttons stay where they are when one page replaces the other. On the
 * Tracklist they lie over the list, which fades out under them.
 */
export default function Transport({
  player,
  onTracklist,
  tracklistShown,
  onOpenPage,
  compact = false,
}: {
  player: PlayerDto | null;
  onTracklist: () => void;
  tracklistShown: boolean;
  onOpenPage: OpenPage;
  /** Tighter vertical chrome on short screens so the cover stays full width. */
  compact?: boolean;
}) {
  const colors = useColors();
  const styles = useStyles();
  const [menu, setMenu] = useState<MenuTarget | null>(null);
  // Interrupted (a call, an AirPlay speaker gone), nothing is heard: Play.
  const playing = player?.positionMoving;
  return (
    <View style={[styles.bar, compact && styles.barCompact, tracklistShown && styles.barFaded]}>
      {/* Opaque before the buttons: they stay sharp. */}
      {tracklistShown ? <Fade id="transportFade" clear={0} opaque={0.4} /> : null}
      {player && <View style={[styles.controls, compact && styles.controlsCompact]}>
        <Pressable
          accessibilityRole="button"
          accessibilityLabel="Previous track"
          // The core restarts the track instead when it is past its first seconds.
          onPress={() => act(() => tapeMobileClient.previousTrack())}
          style={({ pressed }) => [styles.control, compact && styles.controlCompact, pressed && styles.pressed]}
        >
          <SharedIcon name="previous" size={compact ? 32 : 40} />
        </Pressable>
        <Pressable
          accessibilityRole="button"
          accessibilityLabel={playing ? "Pause" : "Play"}
          onPress={() => act(() => tapeMobileClient.togglePlayback())}
          style={({ pressed }) => [styles.toggle, compact && styles.toggleCompact, pressed && styles.pressed]}
        >
          <SharedIcon name={playing ? "pause" : "play"} size={compact ? 46 : 58} />
        </Pressable>
        <Pressable
          accessibilityRole="button"
          accessibilityLabel="Next track"
          onPress={() => act(() => tapeMobileClient.nextTrack())}
          style={({ pressed }) => [styles.control, compact && styles.controlCompact, pressed && styles.pressed]}
        >
          <SharedIcon name="next" size={compact ? 32 : 40} />
        </Pressable>
      </View>}
      <View style={[styles.extras, compact && styles.extrasCompact, !player && styles.idle]}>
        {player && <Pressable
          accessibilityRole="button"
          accessibilityLabel="Tags"
          onPress={(event) =>
            setMenu({
              ...menuAt(
                {
                  kind: "track",
                  id: player.trackId!,
                  title: player.title,
                  artist: player.artist,
                  album: player.album ?? "",
                  albumId: player.albumId,
                  artists: player.artists,
                  artwork: player.artwork,
                },
                event,
              ),
              start: "tags",
            })
          }
          style={({ pressed }) => [styles.side, pressed && styles.pressed]}
        >
          <SharedIcon name="tag" size={24} color={colors.secondary} />
        </Pressable>}
        <PlayerPicker idle={!player} />
        {player && <Pressable
          accessibilityRole="button"
          accessibilityLabel={tracklistShown ? "Back to the player" : "Tracklist"}
          accessibilityState={{ selected: tracklistShown }}
          onPress={onTracklist}
          style={({ pressed }) => [styles.side, pressed && styles.pressed]}
        >
          <SharedIcon name="queue" size={24} color={tracklistShown ? colors.accent : colors.secondary} />
        </Pressable>}
      </View>
      <CatalogMenu target={menu} onOpen={onOpenPage} onClose={() => setMenu(null)} />
    </View>
  );
}

/** Between the bar's edges and its rows, and between its two rows. */
const BAR_PADDING = 8;
const COMPACT_BAR_PADDING = 4;
const ROWS_GAP = 16;
const COMPACT_ROWS_GAP = 4;
/** Its rows' heights: the play button's, the side buttons'. */
const CONTROLS_HEIGHT = 72;
const COMPACT_CONTROLS_HEIGHT = 52;
const EXTRAS_HEIGHT = 44;
/** The bar's height under Now playing, which lays out the rest above it. */
export const TRANSPORT_HEIGHT = BAR_PADDING + CONTROLS_HEIGHT + ROWS_GAP + EXTRAS_HEIGHT + BAR_PADDING;
export const COMPACT_TRANSPORT_HEIGHT =
  COMPACT_BAR_PADDING + COMPACT_CONTROLS_HEIGHT + COMPACT_ROWS_GAP + EXTRAS_HEIGHT + COMPACT_BAR_PADDING;

const useStyles = makeStyles((colors) => ({
  // Both pages hold the bar by its bottom edge: the buttons stay in place.
  // Spread as the system's Music app spreads them.
  bar: {
    paddingHorizontal: 48,
    paddingVertical: BAR_PADDING,
  },
  barCompact: {
    paddingVertical: COMPACT_BAR_PADDING,
  },
  // Room for the fade above the buttons, over the Tracklist's rows.
  barFaded: { paddingTop: 56 },
  controls: {
    height: CONTROLS_HEIGHT,
    flexDirection: "row",
    alignItems: "center",
    justifyContent: "space-between",
  },
  controlsCompact: {
    height: COMPACT_CONTROLS_HEIGHT,
  },
  idle: { justifyContent: "center" },
  extras: {
    flexDirection: "row",
    alignItems: "center",
    justifyContent: "space-between",
    height: EXTRAS_HEIGHT,
    marginTop: ROWS_GAP,
  },
  extrasCompact: {
    marginTop: COMPACT_ROWS_GAP,
  },
  side: {
    width: 44,
    height: 44,
    alignItems: "center",
    justifyContent: "center",
  },
  control: {
    width: 64,
    height: 64,
    alignItems: "center",
    justifyContent: "center",
  },
  controlCompact: {
    width: COMPACT_CONTROLS_HEIGHT,
    height: COMPACT_CONTROLS_HEIGHT,
  },
  toggle: {
    width: 72,
    height: 72,
    alignItems: "center",
    justifyContent: "center",
  },
  toggleCompact: {
    width: COMPACT_CONTROLS_HEIGHT,
    height: COMPACT_CONTROLS_HEIGHT,
  },
  pressed: { opacity: 0.6 },
}));
