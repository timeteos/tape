import React from "react";
import { Image } from "expo-image";
import { Pressable, View, type GestureResponderEvent } from "react-native";
import { Text } from "./Text";
import type { SharedValue } from "react-native-reanimated";
import type { ScrollMemory } from "./scrollMemory";
import CatalogViewport from "./CatalogViewport";
import { railPadding } from "./Rail";
import { artworkUri } from "@/src/tape/artwork";
import { useRailSide } from "@/src/tape/useAppSnapshot";
import SharedIcon from "./SharedIcon";
import { CollectionBadge } from "./Downloads";
import { plural } from "@/src/tape/format";
import type { ArtistDataDto, ArtistRowDto, RailSideDto } from "@/src/tape/types";
import { makeStyles, useColors } from "./theme";
import { PickSlot, usePickAction, usePicking, type PickItem } from "./pick";

/** An artist as the Add music sheet marks it. */
export function artistPick(artist: ArtistRowDto): PickItem {
  return {
    kind: "artist",
    id: artist.artistId,
    title: artist.artistName,
    subtitle: plural(artist.files.tracks, "track"),
    artwork: artist.artwork,
  };
}

/** An artist's row: fixed, so that the rail knows where a row is. */
const ARTIST_HEIGHT = 64;
const AVATAR_SIZE = 44;
const LIST_PADDING_TOP = 6;
const LIST_PADDING_BOTTOM = 24;

/**
 * The artists, one row each, with a placeholder for each artist not loaded.
 * `onVisibleRangeChange` asks for the rows to load.
 */
export default function ArtistsList({
  artists,
  localOnly,
  onOpen,
  onLongPress,
  onVisibleRangeChange,
  scrollKey,
  scrollMemory,
  topInset,
  scrollY,
}: {
  artists: ArtistDataDto;
  /** Whether only what is on this phone is listed: it changes the empty text, and the core starts the listing anew. */
  localOnly: boolean;
  onOpen: (artist: ArtistRowDto) => void;
  /** A long press: the artist's menu opens where it was. */
  onLongPress: (artist: ArtistRowDto, event: GestureResponderEvent) => void;
  onVisibleRangeChange: (start: number, end: number) => void;
  /** The listing shown, and the offsets kept for the ones seen. */
  scrollKey: string;
  scrollMemory: ScrollMemory;
  /** What the top of the Library covers: the list starts under it. */
  topInset: number;
  /** Receives the list's scroll offset. */
  scrollY: SharedValue<number>;
}) {
  const styles = useStyles();
  const railSide = useRailSide();
  return (
    <CatalogViewport
      key={scrollKey}
      total={artists.totalCount}
      window={artists}
      rail={artists.rail}
      rowHeight={ARTIST_HEIGHT}
      scrollKey={scrollKey}
      scrollMemory={scrollMemory}
      scrollY={scrollY}
      topInset={topInset}
      topPadding={LIST_PADDING_TOP}
      bottomPadding={LIST_PADDING_BOTTOM}
      onVisibleRangeChange={onVisibleRangeChange}
      renderRow={(artist) => artist === undefined ? (
        <View style={[styles.artist, railPadding[railSide]]}>
          <View style={styles.avatar} />
          <View style={styles.info}><View style={styles.skeleton} /></View>
        </View>
      ) : (
        <ArtistRow artist={artist} railSide={railSide} onOpen={onOpen} onLongPress={onLongPress} />
      )}
      renderScrubRow={(artist) => {
        const uri = artworkUri(artist?.artwork, AVATAR_SIZE);
        return (
          <View style={[styles.artist, railPadding[railSide]]}>
            <View style={styles.avatar}>
              {uri ? <Image source={{ uri }} contentFit="cover" style={styles.avatarImage} /> : null}
            </View>
            <View style={styles.info}>
              <Text numberOfLines={1} style={styles.name}>{artist ? artist.title || "Unknown artist" : ""}</Text>
              <Text numberOfLines={1} style={[styles.subtitle, styles.scrubSubtitle]}>{artist?.subtitle ?? ""}</Text>
            </View>
          </View>
        );
      }}
      empty={<Text style={styles.empty}>{localOnly ? "Nothing on this phone yet." : "No artists match this selection."}</Text>}
    />
  );
}

/** An artist's row: a tap opens it, a long press its menu; picking, a ⊕ marks it. */
const ArtistRow = React.memo(function ArtistRow({
  artist,
  railSide,
  onOpen,
  onLongPress,
}: {
  artist: ArtistRowDto;
  railSide: RailSideDto;
  onOpen: (artist: ArtistRowDto) => void;
  onLongPress: (artist: ArtistRowDto, event: GestureResponderEvent) => void;
}) {
  const colors = useColors();
  const styles = useStyles();
  const picking = usePicking() != null;
  const pick = artistPick(artist);
  const pickAction = usePickAction(pick);
  const uri = artworkUri(artist.artwork, AVATAR_SIZE);
  return (
    <Pressable
      {...pickAction}
      accessibilityRole="button"
      accessibilityLabel={`Open ${artist.artistName}`}
      onPress={() => onOpen(artist)}
      onLongPress={picking ? undefined : (event) => onLongPress(artist, event)}
      style={({ pressed }) => [styles.artist, railPadding[railSide], pressed && styles.pressed]}
    >
      <View style={styles.avatar}>
        {uri ? (
          <Image
            source={{ uri }}
            contentFit="cover"
            transition={120}
            style={styles.avatarImage}
          />
        ) : (
          <SharedIcon name="person" size={20} color={colors.muted} />
        )}
      </View>
      <View style={styles.info}>
        <Text numberOfLines={1} style={styles.name}>
          {artist.artistName || "Unknown artist"}
        </Text>
        <View style={styles.meta}>
          <Text numberOfLines={1} style={styles.subtitle}>
            {plural(artist.files.tracks, "track")}
          </Text>
          <CollectionBadge artist={artist.artistId} files={artist.files} />
        </View>
      </View>
      {picking ? <PickSlot item={pick} /> : null}
    </Pressable>
  );
});

const useStyles = makeStyles((colors) => ({
  artist: {
    flexDirection: "row",
    alignItems: "center",
    gap: 14,
    height: ARTIST_HEIGHT,
    paddingHorizontal: 16,
  },
  avatar: {
    width: AVATAR_SIZE,
    height: AVATAR_SIZE,
    borderRadius: AVATAR_SIZE / 2,
    overflow: "hidden",
    backgroundColor: colors.surface,
    alignItems: "center",
    justifyContent: "center",
  },
  avatarImage: {
    width: AVATAR_SIZE,
    height: AVATAR_SIZE,
  },
  info: { flex: 1, minWidth: 0 },
  name: { color: colors.text, fontSize: 15, fontWeight: "500" },
  meta: { flexDirection: "row", alignItems: "center", gap: 6, marginTop: 2 },
  subtitle: { color: colors.muted, fontSize: 12, flexShrink: 1 },
  scrubSubtitle: { marginTop: 2 },
  empty: { color: colors.secondary, paddingVertical: 24, textAlign: "center" },
  skeleton: { height: 10, width: "50%", borderRadius: 5, backgroundColor: colors.surface },
  pressed: { opacity: 0.65 },
}));
