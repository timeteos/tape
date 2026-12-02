import React, { useEffect, useEffectEvent, useRef, useState } from "react";
import { Image } from "expo-image";
import {
  ActivityIndicator,
  FlatList,
  PixelRatio,
  Pressable,
  StyleSheet,
  useWindowDimensions,
  View,
} from "react-native";
import { Text } from "./Text";
import { GRID_COLUMNS, GRID_GAP, GRID_GUTTER, GRID_ROW_GAP } from "./albumGrid";
import { COVER_SHARE } from "./CatalogHeading";
import AlbumTile from "./AlbumTile";
import { albumSubject, CatalogMenu, menuAt, MoreButton, trackSubject, type MenuTarget } from "./CatalogMenu";
import PlayBar from "./PlayBar";
import { albumPick } from "./AlbumsList";
import { PickBar, PickDoneButton, pickRowAccessibility, PickSlot, usePicking, type PickItem } from "./pick";
import { trackPick } from "./VirtualizedTrackList";
import { PageLayers, usePageReady } from "./PageLayer";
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
import { pressFile } from "@/src/tape/downloads";
import { plural } from "@/src/tape/format";
import type { TabFocus } from "@/src/tape/useTabFocus";
import { imageUri, useApp } from "@/src/tape/useAppSnapshot";
import type {
  ArtistAlbumDto,
  LibraryDataDto,
  LibraryViewDto,
  RailSideDto,
  TrackRowDto,
} from "@/src/tape/types";
import { fonts, makeStyles, useColors } from "./theme";
import { railPadding, RAIL_WIDTH } from "./Rail";

/** An album or artist page. */
export type CatalogPageTarget = {
  kind: "album" | "artist";
  id: string;
  title: string;
  /** The track the search result pointed at, shown highlighted. */
  highlightTrackId?: string;
};

/** A line of a page: a track, or on an artist's page a line of its albums' grid, or the title of its other tracks. */
type Item =
  | { kind: "track"; track: TrackRowDto }
  | { kind: "albums"; albums: ArtistAlbumDto[] }
  | { kind: "loose" };

type Props = {
  target: CatalogPageTarget;
  /** The catalog's view; the page shows when it is this target's. */
  data: LibraryDataDto | undefined;
  currentTrackId: string | null;
  isPlaying: boolean;
  error: string | null;
  /** Where the back button goes: "Search", "Library". */
  backLabel: string;
  onBack: () => void;
  /** Opens another page in place of this one: a track's "Go to album" or "Go to artist". */
  onOpen: (target: CatalogPageTarget) => void;
  /** The page is not shown (another tab, or a screen over the tabs): it neither goes back nor retargets meanwhile. */
  covered: boolean;
  onPlay: (track: TrackRowDto) => void;
  onPlayAll: (shuffled: boolean) => void;
  /** On an artist's page, the album open over it; its tab keeps it, and the catalog shows it. */
  album?: CatalogPageTarget | null;
  onAlbum?: (album: CatalogPageTarget | null) => void;
};

// Tabs share the catalog. A new tab's commands follow any already sent by the old one.
let catalogNavigation = Promise.resolve();

/**
 * Runs `step` once the catalog commands sent before it are done: a screen
 * that takes the catalog back (the Library, as the Add music sheet closes)
 * shows its view after the sheet's last one.
 */
export function afterCatalogNavigation(step: () => Promise<void>): Promise<void> {
  const next = catalogNavigation.then(step);
  catalogNavigation = next.catch(() => {});
  return next;
}

/** Restores a tab's base view before its page, and returns whether to suspend automatic back navigation. */
export function useShownPage(
  ready: boolean,
  focus: TabFocus,
  wanted: CatalogPageTarget | null,
  library: LibraryViewDto | undefined,
  onError: (error: unknown) => void,
  showBase?: () => Promise<void>,
) {
  // A screen over the tabs leaves this tab in charge of the catalog.
  const active = ready && focus !== "away";
  const kind = wanted?.kind ?? null;
  const id = wanted?.id ?? null;
  const shownBase = useRef<typeof showBase>(undefined);
  const [beforeBase, setBeforeBase] = useState<LibraryViewDto["version"] | null>(null);
  const readVersion = useEffectEvent(() => library?.version ?? null);
  const failed = useEffectEvent(onError);
  // A returning tab can briefly see its own page from the previous tab. Wait
  // for the restored page before treating a change to the base view as a dismissal.
  const restoring = beforeBase != null && wanted != null &&
    (library?.version === beforeBase || pageData(wanted, library?.data) == null);
  if (!restoring && beforeBase != null) setBeforeBase(null);

  // The tab's navigation drives commands. Snapshots confirm what was shown.
  useEffect(() => {
    if (!active) {
      shownBase.current = undefined;
      return;
    }
    let cancelled = false;
    catalogNavigation = catalogNavigation.then(async () => {
      if (cancelled) return;
      const restoreBase = showBase != null && showBase !== shownBase.current;
      shownBase.current = showBase;
      if (restoreBase) {
        if (id != null) setBeforeBase(readVersion());
        await showBase();
      }
      if (cancelled) return;
      if (kind === "album" && id != null) await tapeMobileClient.showAlbum(id);
      else if (kind === "artist" && id != null) await tapeMobileClient.showArtist(id);
      else if (!restoreBase) await tapeMobileClient.closePage();
    }).catch((error) => {
      if (!cancelled) {
        setBeforeBase(null);
        failed(error);
      }
    });
    return () => { cancelled = true; };
  }, [active, kind, id, showBase]);

  return focus !== "here" || restoring;
}

/** The catalog's data when it shows `target`, else `null`. */
export function pageData(target: CatalogPageTarget, data: LibraryDataDto | undefined) {
  if (target.kind === "album" && data?.kind === "albumDetail" && data.albumId === target.id) {
    return data;
  }
  if (target.kind === "artist" && data?.kind === "artistDetail" && data.artistId === target.id) {
    return data;
  }
  return null;
}

/** The tracks of the page, in order. */
export function pageTracks(page: ReturnType<typeof pageData>): TrackRowDto[] {
  if (page == null) return [];
  if (page.kind === "albumDetail") return page.tracks;
  return [
    ...page.sections.albums.flatMap((album) => album.tracks),
    ...page.sections.looseTracks,
  ];
}

/**
 * An album or artist page. An artist's lists its albums: a tap opens the
 * album's page over it, which goes back to the artist.
 */
export default function CatalogPage(props: Props) {
  return props.target.kind === "artist" ? <ArtistPage {...props} /> : <CatalogPageView {...props} />;
}

/** An artist's page, and the page of the album opened from it (which its tab keeps). */
function ArtistPage(props: Props) {
  const album = props.album ?? null;
  const onAlbum = props.onAlbum;
  const page = pageData(props.target, props.data);
  const name = (page?.kind === "artistDetail" ? page.artist?.artistName : null) || props.target.title;
  const openAlbum = (next: CatalogPageTarget) => onAlbum?.(next);
  const closeAlbum = () => onAlbum?.(null);
  return (
    <PageLayers onBack={closeAlbum} under={<CatalogPageView {...props} onOpenAlbum={openAlbum} />}>
      {album != null ? (
        <CatalogPageView
          {...props}
          key={album.id}
          target={album}
          artistId={props.target.id}
          backLabel={name}
          onBack={closeAlbum}
        />
      ) : null}
    </PageLayers>
  );
}

function CatalogPageView(props: Props & {
  onOpenAlbum?: (target: CatalogPageTarget) => void;
  /** An album opened from its artist's page: marking the artist marks it. */
  artistId?: string;
}) {
  const colors = useColors();
  const styles = useStyles();
  const { target, data, onBack, covered } = props;
  const app = useApp();
  const picking = usePicking() != null;
  // A command the core refused (a tag renamed to nothing, a delete that
  // failed) only shows in its status.
  const error = props.error ?? app?.status.lastError ?? null;
  // The page as the catalog shows it; until the catalog shows it again (it
  // turns back to it from another page, or the tab comes back to it), as it
  // last was.
  const current = pageData(target, data);
  const [last, setLast] = useState(current);
  if (current != null && current !== last) setLast(current);
  const failed = current == null && data?.kind === "error" ? data : null;
  const page = current ?? (failed == null ? last : null);
  const tracks = pageTracks(page);
  // Play and Shuffle play the catalog's view: only once it is this page's,
  // not while the page shows what it last showed.
  const playable = current != null && tracks.some((track) => track.file === "local");
  const [menu, setMenu] = useState<MenuTarget | null>(null);

  const { width } = useWindowDimensions();
  // Two covers a line, between the screen's margins.
  const tileWidth = PixelRatio.roundToNearestPixel((width - 2 * GRID_GUTTER - GRID_GAP) / GRID_COLUMNS);
  let items: Item[] = [];
  let artworkPath: string | null = null;
  let title = target.title;
  // The album's artist, over the facts.
  let lead: string | null = null;
  let subtitle = "";
  let files = null;
  if (page?.kind === "albumDetail") {
    items = page.tracks.map((track) => ({ kind: "track", track }));
    artworkPath = page.album?.artworkPath ?? null;
    title = page.album?.albumTitle || title;
    files = page.album?.files ?? null;
    lead = page.album?.artistName || null;
    subtitle = [page.year, plural(page.tracks.length, "track"), page.lengthLabel]
      .filter(Boolean)
      .join(" · ");
  } else if (page?.kind === "artistDetail") {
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
    title = page.artist?.artistName || title;
    files = page.artist?.files ?? null;
    subtitle = [
      plural(page.artist?.albumCount ?? 0, "album"),
      plural(page.artist?.files.tracks ?? tracks.length, "track"),
    ].join(" · ");
  }

  usePageReady(page != null || failed != null || error != null);
  const scope = { kind: target.kind, id: target.id } as const;
  // What the Add music sheet marks of the whole page.
  const pagePick: PickItem = target.kind === "album"
    ? { kind: "album", id: target.id, title, subtitle: lead ?? "", artworkPath, artistId: props.artistId ?? null }
    : { kind: "artist", id: target.id, title, subtitle, artworkPath: null };

  // A page the catalog showed, and that left its data for a listing while it
  // is shown (removed by a sync), goes back instead of waiting for it. Not
  // while it is not shown: the catalog serves another tab meanwhile, and
  // shows the page again as it comes back. Not while the catalog turns from
  // another page to it either.
  const pageKey = `${target.kind}:${target.id}`;
  const shownKey = useRef<string | null>(null);
  const turning = data?.kind === "albumDetail" || data?.kind === "artistDetail";
  const gone = current == null && !turning && failed == null && error == null;
  useEffect(() => {
    if (covered) {
      shownKey.current = null;
      return;
    }
    if (current != null) shownKey.current = pageKey;
    else if (gone && shownKey.current === pageKey) onBack();
  }, [covered, current, gone, pageKey, onBack]);

  return (
    <View style={styles.screen}>
      <ScreenHeader
        title={title}
        onBack={onBack}
        backLabel={props.backLabel}
        trailing={picking ? <PickDoneButton /> :
          <>
            <DownloadsButton />
            {/* The album's menu, as a long press on it elsewhere. */}
            {target.kind === "album" ? (
              <MoreButton
                label={`${title} actions`}
                onPress={(event) => setMenu(menuAt(albumSubject(target.id, title, lead ?? "", artworkPath), event))}
              />
            ) : null}
          </>
        }
      />

      {page == null ? (
        <View style={styles.centered}>
          {failed != null ? (
            <>
              <Text style={styles.errorTitle}>{failed.title}</Text>
              <Text style={styles.muted}>{failed.message}</Text>
            </>
          ) : error != null ? (
            <Text accessibilityRole="alert" style={styles.error}>{error}</Text>
          ) : (
            <ActivityIndicator color={colors.text} />
          )}
        </View>
      ) : (
        <FlatList
          data={items}
          initialNumToRender={14}
          maxToRenderPerBatch={10}
          windowSize={5}
          keyExtractor={(item) =>
            item.kind === "track" ? item.track.id : item.kind === "albums" ? `albums:${item.albums[0].album.albumId}` : "loose"
          }
          contentContainerStyle={styles.listContent}
          ListHeaderComponent={
            // They scroll away with the list.
            <>
              <View style={styles.top}>
                {target.kind === "album" ? (
                  <Artwork path={artworkPath} size={Math.round(width * COVER_SHARE)} />
                ) : null}
                <View style={styles.facts}>
                  {lead ? <Text numberOfLines={1} style={styles.lead}>{lead}</Text> : null}
                  {subtitle ? <Text numberOfLines={1} style={styles.subtitle}>{subtitle}</Text> : null}
                </View>
                {/* An album's files are told; its menu (the "…") downloads them. */}
                {files == null || picking ? null : target.kind === "album" ? (
                  <CollectionSummary files={files} />
                ) : (
                  <CollectionButton scope={scope} name={title} files={files} />
                )}
                {error ? <Text accessibilityRole="alert" style={styles.error}>{error}</Text> : null}
              </View>
              {picking ? <PickBar item={pagePick} /> : (
                <PlayBar
                  disabled={!playable}
                  onPlay={() => props.onPlayAll(false)}
                  onShuffle={() => props.onPlayAll(true)}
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
                    pick={albumPick(album.album, target.id)}
                    onPress={() =>
                      props.onOpenAlbum?.({ kind: "album", id: album.album.albumId, title: album.album.albumTitle })
                    }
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
                number={target.kind === "album" ? item.track.trackNumber : undefined}
                showArtist={target.kind !== "album" || item.track.artist !== lead}
                highlighted={item.track.id === target.highlightTrackId}
                current={item.track.id === props.currentTrackId}
                playing={props.isPlaying}
                onPlay={props.onPlay}
                onLongPress={setMenu}
              />
            )
          }
          ListEmptyComponent={<Text style={[styles.muted, styles.empty]}>No tracks.</Text>}
        />
      )}
      <CatalogMenu target={menu} page={scope} onOpen={props.onOpen} onClose={() => setMenu(null)} />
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
  errorTitle: { color: colors.text, fontSize: 16, fontWeight: "600" },
  artwork: { backgroundColor: colors.raised, borderRadius: 8 },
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
