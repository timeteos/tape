import React, { useCallback, useState } from "react";
import { Image } from "expo-image";
import {
  PixelRatio,
  Pressable,
  StyleSheet,
  useWindowDimensions,
  View,
} from "react-native";
import { FlashList } from "@shopify/flash-list";
import { Text } from "./Text";
import { GRID_COLUMNS, GRID_GAP, GRID_GUTTER, GRID_ROW_GAP } from "./albumGrid";
import { COVER_SHARE } from "./CatalogHeading";
import { CatalogLoading } from "./LibraryListing";
import AlbumTile from "./AlbumTile";
import { albumSubject, CatalogMenu, menuAt, MoreButton, trackSubject, type MenuTarget } from "./CatalogMenu";
import PlayBar from "./PlayBar";
import { albumPick } from "./AlbumsList";
import { PickBar, PickDoneButton, pickRowAccessibility, PickSlot, usePicking, type PickItem } from "./pick";
import { trackPick } from "./VirtualizedTrackList";
import ScreenHeader, { GUTTER } from "./ScreenHeader";
import { TrackSwipe } from "./SwipeRow";
import SharedIcon from "./SharedIcon";

import {
  act,
  CollectionButton,
  CollectionSummary,
  DownloadsButton,
  fileLabel,
  TrackFileIcon,
} from "@/src/components/Downloads";
import { tapeMobileClient } from "@/src/tape/client";
import { usePageReady } from "@/src/navigation/PageStack";
import type { Entry, OpenPage, Route } from "@/src/navigation/routes";
import { pressFile } from "@/src/tape/downloads";
import { plural } from "@/src/tape/format";
import { errorMessage, imageUri, useApp } from "@/src/tape/useAppSnapshot";
import type {
  ArtistAlbumDto,
  DetailDto,
  RailSideDto,
  TrackRowDto,
} from "@/src/tape/types";
import { fonts, makeStyles, useColors } from "./theme";
import { railPadding, RAIL_WIDTH } from "./Rail";

/** A line of a page: a track, or on an artist's page a line of its albums' grid, or the title of its other tracks. */
type Item =
  | { kind: "track"; track: TrackRowDto }
  | { kind: "albums"; albums: ArtistAlbumDto[] }
  | { kind: "loose" };

/** The album or artist the core loaded for a page. */
type Loaded = DetailDto["item"];

/** The tracks of the page, in order. */
function pageTracks(page: Loaded | null): TrackRowDto[] {
  if (page == null) return [];
  if (page.kind === "album") return page.tracks;
  return [
    ...page.sections.albums.flatMap((album) => album.tracks),
    ...page.sections.looseTracks,
  ];
}

/**
 * An album or artist page. An artist's lists its albums: a tap opens the
 * album's page over it. The core serves the page once its entry is on top
 * (ADR 0016); until then, and while the page is covered, it shows what it
 * last showed. A page whose subject is gone is the core's to remove.
 */
export default function CatalogPage({
  entry,
  route,
  backLabel,
  onBack,
  onOpen,
  artistId,
}: {
  entry: Entry;
  route: Extract<Route, { kind: "album" | "artist" }>;
  /** Where the back button goes: "Search", "Library". */
  backLabel: string;
  onBack: () => void;
  /** Opens another page: an artist's album, a track's "Go to album" or "Go to artist". */
  onOpen: OpenPage;
  /** The artist this album was opened from, for the Add music sheet: marking the artist marks it. */
  artistId?: string;
}) {
  const styles = useStyles();
  const app = useApp();
  const [playError, setPlayError] = useState<string | null>(null);
  const picking = usePicking() != null;
  // The page as the core serves it; until it serves it again (the page comes
  // back under another, or the tab comes back to it), as it last was.
  const detail = app?.detail;
  const current = detail != null && detail.entry === entry.id ? detail.item : null;
  const [last, setLast] = useState(current);
  if (current != null && current !== last) setLast(current);
  const page = current ?? last;
  const tracks = pageTracks(page);
  const playable = tracks.some((track) => track.file === "local");
  const player = app?.player ?? null;
  const play = (shuffled: boolean) => {
    setPlayError(null);
    tapeMobileClient
      .playCollection(route.kind, route.id, shuffled)
      .catch((failure) => setPlayError(errorMessage(failure)));
  };
  const playTrack = useCallback((track: TrackRowDto) => {
    // Rows that are not on this phone have no play action (never streams).
    if (track.file !== "local") return;
    setPlayError(null);
    tapeMobileClient.playTrack(track.id).catch((failure) => setPlayError(errorMessage(failure)));
  }, []);
  const [menu, setMenu] = useState<MenuTarget | null>(null);

  const { width } = useWindowDimensions();
  // Two covers a line, between the screen's margins.
  const tileWidth = PixelRatio.roundToNearestPixel((width - 2 * GRID_GUTTER - GRID_GAP) / GRID_COLUMNS);
  let items: Item[] = [];
  let artworkPath: string | null = null;
  let title = entry.title;
  // The album's artist, over the facts, and the page of that artist if it has one.
  let lead: string | null = null;
  let leadId: string | null = null;
  let subtitle = "";
  let files = null;
  if (page?.kind === "album") {
    items = page.tracks.map((track) => ({ kind: "track", track }));
    artworkPath = page.album.artworkPath;
    title = page.album.albumTitle || title;
    files = page.album.files;
    lead = page.album.artistName || null;
    leadId = page.artistId;
    subtitle = [page.year, plural(page.tracks.length, "track"), page.lengthLabel]
      .filter(Boolean)
      .join(" · ");
  } else if (page?.kind === "artist") {
    const loose = page.sections.looseTracks;
    const albums = page.sections.albums;
    const lines: Item[] = [];
    for (let at = 0; at < albums.length; at += GRID_COLUMNS) {
      lines.push({ kind: "albums", albums: albums.slice(at, at + GRID_COLUMNS) });
    }
    items = [
      ...lines,
      ...(loose.length > 0 ? [{ kind: "loose" } as const] : []),
      ...loose.map((track): Item => ({ kind: "track", track })),
    ];
    artworkPath = page.artworkPath;
    title = page.artist.artistName || title;
    files = page.artist.files;
    subtitle = [plural(page.artist.albumCount, "album"), plural(page.artist.files.tracks, "track")].join(" · ");
  }

  usePageReady(page != null);
  const scope = { kind: route.kind, id: route.id } as const;
  // What the Add music sheet marks of the whole page.
  const pagePick: PickItem = route.kind === "album"
    ? { kind: "album", id: route.id, title, subtitle: lead ?? "", artworkPath, artistId: artistId ?? null }
    : {
        kind: "artist",
        id: route.id,
        title,
        subtitle,
        artworkPath: page?.kind === "artist" ? page.artist.artworkPath : null,
      };

  return (
    <View style={styles.screen}>
      <ScreenHeader
        title={title}
        onBack={onBack}
        backLabel={backLabel}
        trailing={picking ? <PickDoneButton /> :
          <>
            <DownloadsButton />
            {/* The album's menu, as a long press on it elsewhere. */}
            {route.kind === "album" ? (
              <MoreButton
                label={`${title} actions`}
                onPress={(event) => setMenu(menuAt(albumSubject(route.id, title, lead ?? "", artworkPath), event))}
              />
            ) : null}
          </>
        }
      />

      {page == null ? (
        <View style={styles.centered}>
          {playError != null ? (
            <Text accessibilityRole="alert" style={styles.error}>{playError}</Text>
          ) : (
            <CatalogLoading />
          )}
        </View>
      ) : (
        <FlashList
          data={items}
          keyExtractor={(item) =>
            item.kind === "track" ? item.track.id : item.kind === "albums" ? `albums:${item.albums[0].album.albumId}` : "loose"
          }
          getItemType={(item) => item.kind}
          contentContainerStyle={styles.listContent}
          ListHeaderComponent={
            // They scroll away with the list.
            <>
              <View style={styles.top}>
                {route.kind === "album" ? (
                  <Artwork path={artworkPath} size={Math.round(width * COVER_SHARE)} />
                ) : artworkPath != null ? (
                  <ArtistBanner
                    path={artworkPath}
                    width={width - 2 * GUTTER}
                    height={Math.round((width - 2 * GUTTER) * 9 / 16)}
                  />
                ) : null}
                <View style={styles.facts}>
                  {lead && leadId != null ? (
                    <Pressable
                      accessibilityRole="link"
                      accessibilityLabel={`Go to ${lead}`}
                      onPress={() => onOpen({ kind: "artist", id: leadId }, lead)}
                    >
                      <Text numberOfLines={1} style={styles.lead}>{lead}</Text>
                    </Pressable>
                  ) : lead ? (
                    <Text numberOfLines={1} style={styles.lead}>{lead}</Text>
                  ) : null}
                  {subtitle ? <Text numberOfLines={1} style={styles.subtitle}>{subtitle}</Text> : null}
                </View>
                {/* An album's files are told; its menu (the "…") downloads them. */}
                {files == null || picking ? null : route.kind === "album" ? (
                  <CollectionSummary files={files} />
                ) : (
                  <CollectionButton scope={scope} name={title} files={files} />
                )}
                {playError ? <Text accessibilityRole="alert" style={styles.error}>{playError}</Text> : null}
              </View>
              {picking ? <PickBar item={pagePick} /> : (
                <PlayBar
                  disabled={!playable}
                  onPlay={() => play(false)}
                  onShuffle={() => play(true)}
                />
              )}
              <View style={styles.divider} />
            </>
          }
          renderItem={({ item }) =>
            item.kind === "albums" ? (
              <View style={styles.albumLine}>
                {item.albums.map((album) => (
                  <AlbumTile
                    key={album.album.albumId}
                    title={album.album.albumTitle}
                    subtitle={plural(album.tracks.length, "track")}
                    artworkPath={album.album.artworkPath}
                    files={album.album.files}
                    style={{ width: tileWidth }}
                    pick={albumPick(album.album, route.id)}
                    onPress={() => onOpen({ kind: "album", id: album.album.albumId }, album.album.albumTitle)}
                    onLongPress={(event) =>
                      setMenu(menuAt(albumSubject(album.album.albumId, album.album.albumTitle, album.album.artistName, album.album.artworkPath), event))
                    }
                  />
                ))}
              </View>
            ) : item.kind === "loose" ? (
              <Text accessibilityRole="header" style={styles.sectionTitle}>Other tracks</Text>
            ) : (
              <TrackRow
                track={item.track}
                railSide={app?.railSide ?? "right"}
                // An album's tracks go by their number, and name their artist
                // only where it is not the album's.
                number={route.kind === "album" ? item.track.trackNumber : undefined}
                showArtist={route.kind !== "album" || item.track.artist !== lead}
                highlighted={item.track.id === entry.track}
                current={item.track.id === (player?.trackId ?? null)}
                playing={player?.status === "playing"}
                onPlay={playTrack}
                onLongPress={setMenu}
              />
            )
          }
          ListEmptyComponent={<Text style={[styles.muted, styles.empty]}>No tracks.</Text>}
        />
      )}
      <CatalogMenu target={menu} page={scope} onOpen={onOpen} onClose={() => setMenu(null)} />
    </View>
  );
}

function Artwork({ path, size }: { path: string | null; size: number }) {
  const styles = useStyles();
  const box = { width: size, height: size };
  return path ? (
    <Image source={{ uri: imageUri(path) }} transition={120} style={[styles.artwork, box]} />
  ) : (
    <View style={[styles.artwork, box]} />
  );
}

function ArtistBanner({ path, width, height }: { path: string; width: number; height: number }) {
  const styles = useStyles();
  return (
    <Image
      source={{ uri: imageUri(path) }}
      contentFit="cover"
      transition={120}
      style={[styles.artistBanner, { width, height }]}
    />
  );
}

const TrackRow = React.memo(function TrackRow({
  track,
  railSide,
  number,
  showArtist,
  highlighted,
  current,
  playing,
  onPlay,
  onLongPress,
}: {
  track: TrackRowDto;
  railSide: RailSideDto;
  /** On an album page: its number there (`null` untagged); elsewhere none. */
  number: number | null | undefined;
  showArtist: boolean;
  highlighted: boolean;
  current: boolean;
  playing: boolean;
  onPlay: (track: TrackRowDto) => void;
  onLongPress: (menu: MenuTarget) => void;
}) {
  const colors = useColors();
  const styles = useStyles();
  const picking = usePicking();
  const local = track.file === "local";
  const pick = trackPick(track);
  const pickA11y = picking != null ? pickRowAccessibility(picking.picks, pick) : null;
  const fileSlot = picking != null ? <PickSlot item={pick} /> : (
    <View style={styles.trackAction}>
      <TrackFileIcon track={track} />
    </View>
  );
  return (
    <TrackSwipe trackId={track.id} enabled={picking == null && local}>
    <Pressable
      // What is on this phone plays; a tap on another row acts on its file.
      // In the Add music sheet, a tap marks it.
      {...pickA11y}
      accessibilityLabel={pickA11y != null ? pickA11y.accessibilityLabel
        : `${track.title}. ${local ? "Play" : fileLabel(track)}`}
      onPress={() => picking != null ? picking.toggle(pick)
        : local ? onPlay(track) : act(() => pressFile(track))}
      onLongPress={picking != null ? undefined : (event) => onLongPress(menuAt(trackSubject(track), event))}
      style={({ pressed }) => [
        styles.trackRow,
        railPadding[railSide],
        highlighted && styles.highlighted,
        pressed && styles.pressed,
      ]}
    >
      {railSide === "right" && fileSlot}
      <View style={[styles.trackIcon, number !== undefined && styles.trackNumber]}>
        {local && (current || number === undefined) ? (
          <SharedIcon
            name={current && playing ? "pause" : "play"}
            size={current ? 14 : 12}
            color={current ? colors.accent : colors.faint}
          />
        ) : number != null ? (
          <Text style={styles.number}>{number}</Text>
        ) : null}
      </View>
      <View style={styles.headerText}>
        <Text numberOfLines={1} style={[styles.rowTitle, current && styles.currentText, !local && styles.remoteText]}>
          {track.title || "Unknown title"}
        </Text>
        {showArtist ? (
          <Text numberOfLines={1} style={styles.rowSubtitle}>{track.artist || "Unknown artist"}</Text>
        ) : null}
      </View>
      <Text style={styles.duration}>{track.durationLabel}</Text>
      {railSide === "left" && fileSlot}
    </Pressable>
    </TrackSwipe>
  );
});

const useStyles = makeStyles((colors) => ({
  screen: { flex: 1, backgroundColor: colors.background },
  centered: { flex: 1, alignItems: "center", justifyContent: "center", gap: 12, padding: 24 },
  listContent: { paddingBottom: 24 },
  top: { alignItems: "center", gap: 12, paddingHorizontal: GUTTER, paddingTop: 8 },
  facts: { alignItems: "center", gap: 4 },
  lead: { color: colors.text, fontSize: 16, fontWeight: "600" },
  subtitle: { color: colors.secondary, fontSize: 13 },
  divider: { backgroundColor: colors.line, height: StyleSheet.hairlineWidth },
  headerText: { flex: 1, minWidth: 0, gap: 4 },
  muted: { color: colors.muted, fontSize: 13 },
  empty: { textAlign: "center", padding: 24 },
  error: { color: colors.error, fontSize: 13 },
  artwork: { backgroundColor: colors.raised, borderRadius: 8 },
  artistBanner: { backgroundColor: colors.raised, borderRadius: 12 },
  // The Library's album grid, without its rail.
  albumLine: { flexDirection: "row", gap: GRID_GAP, paddingHorizontal: GRID_GUTTER, paddingTop: GRID_ROW_GAP },
  sectionTitle: { color: colors.muted, fontSize: 13, fontWeight: "600", paddingHorizontal: 16, paddingTop: 16, paddingBottom: 4 },
  trackRow: {
    alignItems: "center",
    flexDirection: "row",
    minHeight: 56,
    paddingVertical: 8,
  },
  highlighted: { backgroundColor: colors.accentTint },
  trackIcon: { width: 16, alignItems: "center", marginRight: 10 },
  trackNumber: { width: 22 },
  number: { color: colors.muted, fontSize: 13, fontFamily: fonts.mono, fontVariant: ["tabular-nums"] },
  rowTitle: { color: colors.text, fontSize: 15 },
  rowSubtitle: { color: colors.muted, fontSize: 12 },
  currentText: { color: colors.accent },
  remoteText: { color: colors.muted },
  duration: { marginLeft: 10, color: colors.muted, fontSize: 12, fontFamily: fonts.mono, fontVariant: ["tabular-nums"] },
  trackAction: { width: RAIL_WIDTH, alignItems: "center" },
  pressed: { opacity: 0.6 },
}));
