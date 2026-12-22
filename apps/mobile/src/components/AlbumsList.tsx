import { View, type GestureResponderEvent } from "react-native";
import { Image } from "expo-image";
import { Text } from "./Text";
import type { SharedValue } from "react-native-reanimated";
import type { ScrollMemory } from "./scrollMemory";
import CatalogViewport from "./CatalogViewport";
import { RAIL_WIDTH } from "./Rail";
import { artworkUri } from "@/src/tape/artwork";
import { useRailSide } from "@/src/tape/useAppSnapshot";
import {
  CAPTION_HEIGHT,
  COVER_RADIUS,
  GRID_COLUMNS,
  GRID_GUTTER,
  GRID_ROW_GAP,
  SUBTITLE_LINE,
  TITLE_LINE,
  useCoverWidth,
} from "./albumGrid";
import AlbumTile from "./AlbumTile";
import type { AlbumDataDto, AlbumRowDto } from "@/src/tape/types";
import { makeStyles } from "./theme";
import type { PickItem } from "./pick";

/** An album as the Add music sheet marks it. */
export function albumPick(album: AlbumRowDto, artistId: string | null = null): PickItem {
  return {
    kind: "album",
    id: album.albumId,
    title: album.albumTitle,
    subtitle: album.artistName,
    artwork: album.artwork,
    artistIds: artistId == null ? [] : [artistId],
  };
}

const LIST_PADDING_TOP = 14;
const LIST_PADDING_BOTTOM = 24;

/**
 * The albums as a two-column grid of covers, with a placeholder for each
 * album not loaded. `onVisibleRangeChange` asks for the rows to load.
 */
export default function AlbumsList({
  albums,
  localOnly,
  onOpen,
  onLongPress,
  onVisibleRangeChange,
  scrollKey,
  scrollMemory,
  topInset,
  scrollY,
}: {
  albums: AlbumDataDto;
  /** Whether only what is on this phone is listed: it changes the empty text, and the core starts the listing anew. */
  localOnly: boolean;
  onOpen: (album: AlbumRowDto) => void;
  /** A long press: the album's menu opens where it was. */
  onLongPress: (album: AlbumRowDto, event: GestureResponderEvent) => void;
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
  const width = useCoverWidth();
  // A line is as high whatever its albums: the rail knows where a row is.
  const cell = { width, height: width + CAPTION_HEIGHT };
  const rowHeight = cell.height + GRID_ROW_GAP;
  return (
    <CatalogViewport
      key={scrollKey}
      total={albums.totalCount}
      window={albums}
      rail={albums.rail}
      rowHeight={rowHeight}
      columns={GRID_COLUMNS}
      scrollKey={scrollKey}
      scrollMemory={scrollMemory}
      scrollY={scrollY}
      topInset={topInset}
      topPadding={LIST_PADDING_TOP}
      bottomPadding={LIST_PADDING_BOTTOM}
      lineStyle={[styles.line, styles[railSide]]}
      onVisibleRangeChange={onVisibleRangeChange}
      renderRow={(album) => album === undefined ? (
        <View style={cell}>
          <View style={styles.art} />
          <View style={[styles.skeleton, { width: "70%", marginTop: 12 }]} />
          <View style={[styles.skeleton, { width: "40%", marginTop: 8 }]} />
        </View>
      ) : (
        <AlbumTile
          albumId={album.albumId}
          title={album.albumTitle}
          subtitle={album.artistName}
          year={album.year}
          artwork={album.artwork}
          size={width}
          files={album.files}
          style={cell}
          pick={albumPick(album)}
          onPress={() => onOpen(album)}
          onLongPress={(event) => onLongPress(album, event)}
        />
      )}
      renderScrubRow={(album) => {
        const uri = artworkUri(album?.artwork, width);
        return (
          <View style={cell}>
            <Image
              source={uri ? { uri } : null}
              recyclingKey={album && String(album.index)}
              transition={0}
              style={styles.art}
            />
            <Text numberOfLines={1} style={styles.title}>{album ? album.title || "Unknown album" : ""}</Text>
            <View style={styles.meta}>
              <Text numberOfLines={1} style={styles.subtitle}>{album?.subtitle ?? ""}</Text>
              {album?.detail != null ? <Text style={styles.year}>{album.detail}</Text> : null}
            </View>
          </View>
        );
      }}
      empty={<Text style={styles.empty}>{localOnly ? "Nothing on this phone yet." : "No albums match this selection."}</Text>}
    />
  );
}

const useStyles = makeStyles((colors) => ({
  line: { paddingHorizontal: GRID_GUTTER, justifyContent: "space-between" },
  left: { paddingLeft: RAIL_WIDTH },
  right: { paddingRight: RAIL_WIDTH },
  art: {
    width: "100%",
    aspectRatio: 1,
    borderRadius: COVER_RADIUS,
    backgroundColor: colors.surface,
    alignItems: "center",
    justifyContent: "center",
  },
  empty: { color: colors.secondary, paddingVertical: 24, textAlign: "center" },
  skeleton: { height: 10, borderRadius: 5, backgroundColor: colors.surface },
  title: { color: colors.text, fontSize: 14, fontWeight: "500", lineHeight: TITLE_LINE, marginTop: 8 },
  meta: { flexDirection: "row", alignItems: "center", justifyContent: "space-between", gap: 6, height: SUBTITLE_LINE, marginTop: 2 },
  subtitle: { color: colors.muted, fontSize: 12, lineHeight: SUBTITLE_LINE, flexShrink: 1 },
  year: { color: colors.muted, fontSize: 12, lineHeight: SUBTITLE_LINE, fontVariant: ["tabular-nums"] },
}));
