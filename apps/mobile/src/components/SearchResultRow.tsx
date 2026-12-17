import { searchPlayable } from "@/src/tape/availability";
import { useRemote } from "@/src/tape/useTarget";
import { Image, Pressable, View } from "react-native";

import { albumSubject, menuAt, trackSubject, type MenuTarget } from "./CatalogMenu";
import { pickRowAccessibility, PickSlot, usePickAction, usePicking, type PickItem } from "./pick";
import SharedIcon from "./SharedIcon";
import { TrackSwipe } from "./SwipeRow";
import { Text } from "./Text";
import { fonts, makeStyles, useColors } from "./theme";

import type { SearchResultDto } from "@/src/tape/types";
import { artworkUri } from "@/src/tape/artwork";

/** A search result as the Add music sheet marks it. */
export function resultPick(item: SearchResultDto): PickItem {
  switch (item.kind) {
    case "artist":
      return { kind: "artist", id: item.id, title: item.name, subtitle: "Artist", artwork: item.artwork };
    case "album":
      return { kind: "album", id: item.id, title: item.title, subtitle: item.artist, artwork: item.artwork };
    case "track":
      return {
        kind: "track",
        id: item.id,
        title: item.title,
        subtitle: [item.artist, item.album].filter(Boolean).join(" · "),
        artwork: item.artwork,
        albumId: item.albumId,
        artistIds: item.artists.map((artist) => artist.id),
      };
  }
}

function formatTrackDuration(seconds: number): string | null {
  if (seconds <= 0) return null;
  const minutes = Math.floor(seconds / 60);
  const secs = seconds % 60;
  return `${minutes}:${String(secs).padStart(2, "0")}`;
}

function joinDetail(parts: (string | number | null | undefined)[]): string {
  const nonEmpty = parts
    .map((p) => (p == null ? "" : String(p)))
    .filter((p) => p.length > 0);
  return nonEmpty.length > 0 ? ` · ${nonEmpty.join(" · ")}` : "";
}

/**
 * A result: a tap opens it; a long press on an album or a track opens its
 * menu. In the Add music sheet, a ⊕ at its end marks it, and there is no menu.
 */
export default function SearchResultRow({
  item,
  onPress,
  onMenu,
}: {
  item: SearchResultDto;
  onPress: (item: SearchResultDto) => void;
  onMenu?: (menu: MenuTarget) => void;
}) {
  const remote = useRemote();
  const colors = useColors();
  const styles = useStyles();
  const thumbnailSize = item.kind === "artist" ? 44 : item.kind === "album" ? 52 : 34;
  const uri = artworkUri(item.artwork, thumbnailSize);
  const pickingValue = usePicking();
  const picking = pickingValue != null;
  const pick = resultPick(item);
  const pickAction = usePickAction(pick);

  const title = item.kind === "artist" ? item.name : item.title;
  const kindLabel = item.kind === "artist" ? "Artist" : item.kind === "album" ? "Album" : "Track";
  const detailRest =
    item.kind === "artist"
      ? ""
      : item.kind === "album"
        ? joinDetail([item.artist, item.year])
        : joinDetail([item.artist, item.album]);

  const duration = item.kind === "track" ? formatTrackDuration(item.durationSeconds) : null;
  const accessibilityLabel =
    item.kind === "track"
      ? `${title || "Unknown"}, track by ${item.artist}${duration ? `, ${duration}` : ""}`
      : `${title || "Unknown"}, ${kindLabel}${detailRest}`;

  // Picking, a tap on a track marks it (an album or an artist opens, and marks by its action).
  const a11y = pickingValue != null && item.kind === "track"
    ? pickRowAccessibility(pickingValue.picks, pick)
    : { ...pickAction, accessibilityRole: "button" as const, accessibilityLabel };

  const rowKindStyle =
    item.kind === "album"
      ? styles.albumRow
      : item.kind === "artist"
        ? styles.artistRow
        : styles.trackRow;

  const row = (
    <Pressable
      {...a11y}
      onPress={() => onPress(item)}
      onLongPress={
        onMenu == null || picking ? undefined : item.kind === "album"
          ? (event) => onMenu(menuAt(albumSubject(item.id, item.title, item.artist, item.artwork), event))
          : item.kind === "track"
            ? (event) => onMenu(menuAt(trackSubject(item), event))
            : undefined
      }
      style={({ pressed }) => [styles.row, rowKindStyle, pressed && styles.rowPressed]}
    >
      <View style={styles.slot}>
        {item.kind === "artist" ? (
          uri ? (
            <Image source={{ uri }} style={styles.artistImage} />
          ) : (
            <View style={styles.artistThumb}>
              <SharedIcon name="person" size={20} color={colors.secondary} />
            </View>
          )
        ) : item.kind === "album" ? (
          uri ? (
            <Image source={{ uri }} style={styles.albumThumb} />
          ) : (
            <View style={styles.albumFallback}>
              <SharedIcon name="waveform" size={22} color={colors.muted} />
            </View>
          )
        ) : uri ? (
          <Image source={{ uri }} style={styles.trackThumb} />
        ) : (
          <View style={styles.trackFallback}>
            <SharedIcon name="waveform" size={14} color={colors.muted} />
          </View>
        )}
      </View>
      <View style={styles.rowText}>
        <Text numberOfLines={1} style={styles.rowTitle}>
          {title || "Unknown"}
        </Text>
        <Text numberOfLines={1} style={styles.rowDetail}>
          <Text style={styles.rowKind}>{kindLabel}</Text>
          {detailRest}
        </Text>
      </View>
      {picking ? (
        <PickSlot item={pick} />
      ) : item.kind === "track" ? (
        duration != null ? (
          <Text style={styles.duration}>{duration}</Text>
        ) : null
      ) : (
        <SharedIcon name="chevron" size={16} color={colors.faint} />
      )}
    </Pressable>
  );
  return item.kind === "track" ? (
    <TrackSwipe trackId={item.id} enabled={!picking && searchPlayable(item, remote)}>
      {row}
    </TrackSwipe>
  ) : (
    row
  );
}


const useStyles = makeStyles((colors) => ({
  row: {
    alignItems: "center",
    flexDirection: "row",
    gap: 14,
    paddingHorizontal: 16,
  },
  albumRow: { minHeight: 72, paddingVertical: 10 },
  artistRow: { minHeight: 62, paddingVertical: 9 },
  trackRow: { minHeight: 54, paddingVertical: 8 },
  rowPressed: { backgroundColor: colors.active },
  slot: { alignItems: "center", justifyContent: "center", width: 52 },
  artistThumb: {
    alignItems: "center",
    backgroundColor: colors.raised,
    borderRadius: 22,
    height: 44,
    justifyContent: "center",
    width: 44,
  },
  artistImage: {
    backgroundColor: colors.raised,
    borderRadius: 22,
    height: 44,
    width: 44,
  },
  albumThumb: { backgroundColor: colors.raised, borderRadius: 6, height: 52, width: 52 },
  albumFallback: {
    alignItems: "center",
    backgroundColor: colors.raised,
    borderRadius: 6,
    height: 52,
    justifyContent: "center",
    width: 52,
  },
  trackThumb: { backgroundColor: colors.raised, borderRadius: 4, height: 34, width: 34 },
  trackFallback: {
    alignItems: "center",
    backgroundColor: colors.raised,
    borderRadius: 4,
    height: 34,
    justifyContent: "center",
    width: 34,
  },
  duration: {
    color: colors.faint,
    fontFamily: fonts.mono,
    fontSize: 12,
    fontVariant: ["tabular-nums"],
  },
  rowText: { flex: 1, minWidth: 0, gap: 3 },
  rowTitle: { color: colors.text, fontSize: 16 },
  rowKind: { color: colors.faint },
  rowDetail: { color: colors.muted, fontSize: 13 },
}));
