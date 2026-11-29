import { useState, type ReactNode } from "react";
import { Pressable, StyleSheet, View } from "react-native";

import { act } from "@/src/components/Downloads";
import { tapeMobileClient } from "@/src/tape/client";
import type { PlayerDto } from "@/src/tape/types";
import { CatalogMenu, menuAt, type MenuTarget } from "./CatalogMenu";
import type { CatalogPageTarget } from "./CatalogPage";
import SharedIcon from "./SharedIcon";
import { makeStyles, useColors } from "./theme";

/**
 * The player's buttons in one row at the bottom of Now playing and of the
 * Tracklist: the track's tags, previous, play or pause, next, and the
 * tracklist. On the Tracklist that last one is lit, and goes back to Now
 * playing. Both pages give it the same bottom edge, so the buttons stay
 * where they are when one page replaces the other.
 */
export default function Transport({
  player,
  onTracklist,
  tracklistShown,
  onOpenPage,
  above,
}: {
  /** A player with a track loaded. */
  player: PlayerDto;
  onTracklist: () => void;
  tracklistShown: boolean;
  onOpenPage: (page: CatalogPageTarget) => void;
  /** Drawn along the bar's top edge, over its line; it takes no room. */
  above?: ReactNode;
}) {
  const colors = useColors();
  const styles = useStyles();
  const [menu, setMenu] = useState<MenuTarget | null>(null);
  const playing = player.status === "playing";
  return (
    <View style={[styles.bar, tracklistShown && styles.barLined]}>
      {above}
      <View style={styles.controls}>
        <Pressable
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
                  artistId: player.artistId,
                  artworkPath: player.artworkPath,
                },
                event,
              ),
              start: "tags",
            })
          }
          style={({ pressed }) => [styles.side, pressed && styles.pressed]}
        >
          <SharedIcon name="tag" size={22} color={colors.secondary} />
        </Pressable>
        <Pressable
          accessibilityRole="button"
          accessibilityLabel="Previous track"
          // The core restarts the track instead when it is past its first seconds.
          onPress={() => act(() => tapeMobileClient.previousTrack())}
          style={({ pressed }) => [styles.control, pressed && styles.pressed]}
        >
          <SharedIcon name="previous" size={28} />
        </Pressable>
        <Pressable
          accessibilityRole="button"
          accessibilityLabel={playing ? "Pause" : "Play"}
          onPress={() => act(() => tapeMobileClient.togglePlayback())}
          style={({ pressed }) => [styles.toggle, pressed && styles.pressed]}
        >
          <SharedIcon name={playing ? "pause" : "play"} size={32} color={colors.background} />
        </Pressable>
        <Pressable
          accessibilityRole="button"
          accessibilityLabel="Next track"
          onPress={() => act(() => tapeMobileClient.nextTrack())}
          style={({ pressed }) => [styles.control, pressed && styles.pressed]}
        >
          <SharedIcon name="next" size={28} />
        </Pressable>
        <Pressable
          accessibilityRole="button"
          accessibilityLabel={tracklistShown ? "Back to the player" : "Tracklist"}
          accessibilityState={{ selected: tracklistShown }}
          onPress={onTracklist}
          style={({ pressed }) => [styles.side, pressed && styles.pressed]}
        >
          <SharedIcon name="queue" size={22} color={tracklistShown ? colors.accent : colors.secondary} />
        </Pressable>
      </View>
      <CatalogMenu target={menu} onOpen={onOpenPage} onClose={() => setMenu(null)} />
    </View>
  );
}

const useStyles = makeStyles((colors) => ({
  // The line is there on both pages, seen only under the Tracklist's list:
  // it keeps the buttons at the same height.
  bar: {
    borderTopWidth: StyleSheet.hairlineWidth,
    borderTopColor: "transparent",
    paddingHorizontal: 24,
    paddingVertical: 12,
  },
  barLined: { borderTopColor: colors.line },
  controls: {
    flexDirection: "row",
    alignItems: "center",
    justifyContent: "space-between",
  },
  side: {
    width: 44,
    height: 44,
    alignItems: "center",
    justifyContent: "center",
  },
  control: {
    width: 56,
    height: 56,
    alignItems: "center",
    justifyContent: "center",
  },
  toggle: {
    width: 72,
    height: 72,
    borderRadius: 36,
    backgroundColor: colors.text,
    alignItems: "center",
    justifyContent: "center",
  },
  pressed: { opacity: 0.6 },
}));
