import type { AlbumSortAttributeDto, CatalogVersion, TrackSortAttributeDto } from "tape-mobile-bridge";
import { useCallback, useEffect, useMemo, useRef, useState, type ComponentRef } from "react";
import { useLocalSearchParams } from "expo-router";
import { useSharedValue } from "react-native-reanimated";
import { ActivityIndicator, BackHandler, Image, PixelRatio, Pressable, ScrollView, StyleSheet, View } from "react-native";
import { Text } from "@/src/components/Text";

import AlbumsList from "@/src/components/AlbumsList";
import ArtistsList from "@/src/components/ArtistsList";
import CatalogPage, { useShownPage, type CatalogPageTarget } from "@/src/components/CatalogPage";
import { DownloadsButton } from "@/src/components/Downloads";
import { PageLayers, PageReady } from "@/src/components/PageLayer";
import { ScrollMemory } from "@/src/components/scrollMemory";
import PlayBar from "@/src/components/PlayBar";
import { Item, PopupMenu, Separator, usePopupMenuStyles, type PopupAnchor } from "@/src/components/PopupMenu";
import ScreenHeader from "@/src/components/ScreenHeader";
import SharedIcon, { type SharedIconName } from "@/src/components/SharedIcon";
import CatalogHeading from "@/src/components/CatalogHeading";
import { CollapsingCatalogTop } from "@/src/components/CollapsingCatalog";
import { COVER_RADIUS, GRID_GAP } from "@/src/components/albumGrid";
import { SheetFrame } from "@/src/components/Sheet";
import { NewTagView } from "@/src/components/TagSheets";
import {
  albumSubject,
  artistSubject,
  CatalogMenu,
  menuAt,
  MoreButton,
  tagSubject,
  trackSubject,
  type MenuTarget,
} from "@/src/components/CatalogMenu";
import VirtualizedTrackList from "@/src/components/VirtualizedTrackList";
import { tapeMobileClient } from "@/src/tape/client";
import { useTabFocus, useTabRoot } from "@/src/tape/useTabFocus";
import { formatBytes } from "@/src/tape/downloads";
import { plural } from "@/src/tape/format";
import { errorMessage, imageUri, useAppSnapshot } from "@/src/tape/useAppSnapshot";
import type { LibraryDataDto, LibraryViewDto, TagDto, TrackRowDto } from "@/src/tape/types";
import { fonts, makeStyles, useColors } from "@/src/components/theme";

const GROUPS = [
  { kind: "track", label: "Tracks", icon: "playing" },
  { kind: "album", label: "Albums", icon: "library" },
  { kind: "artist", label: "Artists", icon: "person" },
] as const satisfies readonly { kind: string; label: string; icon: SharedIconName }[];
type Group = (typeof GROUPS)[number]["kind"];
type Destination = { kind: Group } | { kind: "tag"; id: string };
type ListingData = Extract<LibraryDataDto, { kind: Group }>;

/** A tag's own order of its songs: it has no direction. */
const TAG_ORDER_SORT = { value: "tagOrder", label: "Order", directionless: true } as const;
const TRACK_SORTS: SortOption<TrackSortAttributeDto>[] = [
  { value: "artist", label: "Artist" },
  { value: "title", label: "Title" },
  { value: "album", label: "Album" },
  { value: "year", label: "Year" },
  { value: "duration", label: "Duration" },
];
const ALBUM_SORTS: SortOption<AlbumSortAttributeDto>[] = [
  { value: "title", label: "Title" },
  { value: "artist", label: "Artist" },
  { value: "year", label: "Year" },
];

export default function LibraryScreen() {
  const colors = useColors();
  const styles = useStyles();
  const { browse, tagId, pageKind, pageId, pageTitle, highlightTrackId } = useLocalSearchParams<{
    browse?: string;
    tagId?: string;
    pageKind?: "album" | "artist";
    pageId?: string;
    pageTitle?: string;
    highlightTrackId?: string;
  }>();
  const app = useAppSnapshot();
  const snapshot = app.state?.state === "home" ? app.state.app : null;
  const [destination, setDestination] = useState<Destination | null>(null);
  const [page, setPage] = useState<CatalogPageTarget | null>(null);
  const [menu, setMenu] = useState<MenuTarget | null>(null);
  const [newTag, setNewTag] = useState(false);
  const [actionError, setActionError] = useState<string | null>(null);
  const [scrollMemory] = useState(() => new ScrollMemory());
  const [gridWidth, setGridWidth] = useState(0);
  const density = PixelRatio.get();
  const tileWidth = Math.max(0, Math.floor((gridWidth - GRID_GAP) * density / 2) / density);
  const runAction = useCallback((action: () => Promise<void>) => {
    setActionError(null);
    action().catch((error) => setActionError(errorMessage(error)));
  }, []);
  const ready = snapshot != null;
  // No Library screen state outlives the library session.
  if (!ready) {
    if (destination != null) setDestination(null);
    if (page != null) setPage(null);
    if (menu != null) setMenu(null);
    if (newTag) setNewTag(false);
    scrollMemory.clear();
  }
  const localOnly = snapshot?.library.localOnly ?? false;
  const catalogVersion = snapshot?.library.version ?? null;
  /** Opens a listing, with `withPage` open over it. */
  const open = useCallback((next: Destination, withPage: CatalogPageTarget | null = null) => {
    setPage(withPage);
    setDestination(next);
  }, []);
  const showDestination = useCallback((dest: Destination) => {
    setActionError(null);
    return tapeMobileClient.dispatchLibrary(dest.kind === "tag"
      ? { kind: "showTag", tagId: dest.id }
      : { kind: "showGroup", group: dest.kind });
  }, []);
  const seenBrowse = useRef<string | undefined>(undefined);
  useEffect(() => {
    // A Home shortcut opens the same destination as tapping the tile; the
    // player's artist or album, its page over the Albums or the Artists.
    // The params are a URL's: their kind is checked, not trusted.
    const request: [Destination, CatalogPageTarget | null] | null = tagId
      ? [{ kind: "tag", id: tagId }, null]
      : (pageKind === "album" || pageKind === "artist") && typeof pageId === "string" && pageId !== ""
        ? [{ kind: pageKind }, { kind: pageKind, id: pageId, title: pageTitle ?? "", highlightTrackId: highlightTrackId || undefined }]
        : null;
    if (!ready || !browse || request == null || browse === seenBrowse.current) return;
    seenBrowse.current = browse;
    open(...request);
  }, [ready, browse, tagId, pageKind, pageId, pageTitle, highlightTrackId, open]);
  const openPage = useCallback((next: CatalogPageTarget) => setPage(next), []);
  const closePage = useCallback(() => setPage(null), []);
  // The album open over an artist's page, for the page it was opened on.
  const [opened, setOpened] = useState<{ on: CatalogPageTarget; album: CatalogPageTarget } | null>(null);
  const album = opened != null && opened.on === page ? opened.album : null;
  const focus = useTabFocus();
  const showListing = useMemo(
    () => destination == null ? undefined : () => showDestination(destination),
    [destination, showDestination],
  );
  const pageCovered = useShownPage(
    ready, focus, album ?? page, snapshot?.library,
    (error) => setActionError(errorMessage(error)), showListing,
  );
  const back = useCallback(() => {
    setDestination(null);
    setActionError(null);
  }, []);
  useTabRoot(() => {
    if (page) closePage();
    back();
  });
  useEffect(() => {
    if (focus !== "here" || !destination) return;
    // Back closes the album over an artist's page, the page, then the listing.
    const subscription = BackHandler.addEventListener("hardwareBackPress", () => {
      if (album != null) setOpened(null);
      else if (page) closePage();
      else back();
      return true;
    });
    return () => subscription.remove();
  }, [focus, destination, page, album, closePage, back]);

  const data = snapshot?.library.data;
  const tags = snapshot?.tags.tags ?? [];
  const tag = destination?.kind === "tag" ? tags.find((tag) => tag.id === destination.id) : undefined;
  const title = destination?.kind === "tag" ? tag?.name ?? "Tag" :
    GROUPS.find((group) => group.kind === destination?.kind)?.label ?? "Library";
  const listingTags = snapshot?.library.listingTags;
  // Wait for the destination's own listing. Home, detail pages and listings
  // for another destination can still be in the snapshot.
  const listing = destination?.kind === "tag"
    ? data?.kind === "track" && listingTags?.length === 1 && listingTags[0] === destination.id
      ? data : null
    : destination && listingTags === null && data?.kind === destination.kind ? data : null;
  const destinationKey = destination?.kind === "tag" ? `tag:${destination.id}` : destination?.kind;
  const view = snapshot?.library;
  const scrollKey = view?.scrollKey;
  const [lastListing, setLastListing] = useState<{
    key: string;
    data: ListingData;
    view: LibraryViewDto;
    scrollKey: string;
  } | null>(null);
  // Another tab can replace the shared catalog while this destination stays
  // open. Keep its list mounted so the native scroll position survives.
  const liveListing = destinationKey != null && listing != null && view != null && scrollKey != null;
  const unavailable = destination?.kind === "tag" && ready && !tag;
  const savedListing = lastListing?.key === destinationKey && ready &&
    (liveListing || (!unavailable && actionError == null)) ? lastListing : null;
  if (liveListing && (lastListing?.view !== view || lastListing.key !== destinationKey)) {
    setLastListing({ key: destinationKey, data: listing, view, scrollKey });
  } else if (!liveListing && savedListing == null && lastListing != null) {
    setLastListing(null);
  }
  const error = actionError ?? snapshot?.status.lastError ?? app.error;
  const player = snapshot?.player;
  const playTrack = (track: TrackRowDto) => runAction(() => tapeMobileClient.playTrack(track.id));

  return (
    <View style={styles.screen}>
      <PageLayers
        onBack={back}
        under={
          <>
            <ScreenHeader title="Library" trailing={<DownloadsButton />} />
            {snapshot ? (
              <ScrollView contentContainerStyle={styles.home}>
                <View>
                  {GROUPS.map((group) => (
                    <Pressable key={group.kind} accessibilityRole="button"
                      onPress={() => open({ kind: group.kind })}
                      style={({ pressed }) => [styles.row, pressed && styles.pressed]}>
                      {/* The desktop sidebar's icons. */}
                      <SharedIcon name={group.icon} size={20} color={colors.secondary} />
                      <Text style={[styles.rowLabel, styles.rowGrow]}>{group.label}</Text>
                      <SharedIcon name="chevron" size={18} color={colors.faint} />
                    </Pressable>
                  ))}
                </View>
                <View style={styles.section}>
                  <Text accessibilityRole="header" style={styles.rowLabel}>Tags</Text>
                  <Pressable accessibilityRole="button" onPress={() => setNewTag(true)}>
                    <Text style={styles.text}>New tag</Text>
                  </Pressable>
                </View>
                <View style={styles.grid} onLayout={(event) => setGridWidth(event.nativeEvent.layout.width)}>
                  {tileWidth > 0 && tags.map((tag) => {
                    const uri = tag.imageUri ? imageUri(tag.imageUri) : null;
                    return (
                      <Pressable key={tag.id} accessibilityRole="button"
                        accessibilityLabel={tag.name}
                        onPress={() => open({ kind: "tag", id: tag.id })}
                        onLongPress={(event) => setMenu(menuAt(tagSubject(tag), event))}
                        style={({ pressed }) => [{ width: tileWidth }, pressed && styles.pressed]}>
                        <View style={styles.square}>
                          {uri ? <Image source={{ uri }} style={StyleSheet.absoluteFill} /> :
                            <Text style={styles.hash}>#</Text>}
                        </View>
                        <Text numberOfLines={1} style={styles.tileName}>{tag.name}</Text>
                        <Text numberOfLines={1} style={styles.tileDetail}>{plural(tag.files.tracks, "track")}</Text>
                      </Pressable>
                    );
                  })}
                </View>
              </ScrollView>
            ) : error ? (
              <Pressable onPress={app.refresh}><Text accessibilityRole="alert" style={styles.error}>{error}</Text></Pressable>
            ) : <CatalogLoading />}
          </>
        }
      >
        {destination ? (
          <View key={destinationKey} style={styles.routed}>
            {/* The listing slides in once its rows are there. */}
            <PageReady ready={savedListing != null || actionError != null || unavailable} />
            <PageLayers
              onBack={closePage}
              under={
                <>
                  <ScreenHeader title={title} onBack={back} backLabel="Library"
                    trailing={<><DownloadsButton />{listing && catalogVersion != null && <SortFilterButton
                      sort={listing.kind === "track" ? {
                        options: bindSort(trackSortOptions(listing.sort, tag != null),
                          (attribute, ascending) => runAction(() => tapeMobileClient.dispatchLibrary({ kind: "sortTracks", version: catalogVersion, attribute, ascending }))),
                        keys: listing.sort,
                      } : listing.kind === "album" ? {
                        options: bindSort(ALBUM_SORTS, (attribute, ascending) =>
                          runAction(() => tapeMobileClient.dispatchLibrary({ kind: "sortAlbums", version: catalogVersion, attribute, ascending }))),
                        keys: listing.sort,
                      } : null}
                      localOnly={localOnly}
                      onLocalOnly={(next) => runAction(() => tapeMobileClient.dispatchLibrary({ kind: "setLocalOnly", localOnly: next }))}
                    />}
                    {/* A tag's actions, as a long press on its tile. */}
                    {tag ? (
                      <MoreButton label={`${tag.name} actions`} onPress={(event) => setMenu(menuAt(tagSubject(tag), event))} />
                    ) : null}</>}
                  />
                  {savedListing ? (
                    <LibraryListing
                      key={destinationKey}
                      listing={savedListing.data}
                      catalogVersion={savedListing.view.version}
                      scrollKey={savedListing.scrollKey}
                      localOnly={savedListing.view.localOnly}
                      header={savedListing.view.header}
                      tag={tag}
                      scrollMemory={scrollMemory}
                      covered={!liveListing || page != null || focus !== "here"}
                      currentTrackId={player?.trackId ?? null}
                      onPlay={playTrack}
                      runAction={runAction}
                      onOpen={openPage}
                      onMenu={setMenu}
                    />
                  ) : page ? null : actionError || unavailable ? (
                    <View style={styles.centered}>
                      <Text accessibilityRole="alert" style={styles.error}>{actionError ?? "This tag is no longer available."}</Text>
                      {tag || destination.kind !== "tag" ? (
                        <Pressable accessibilityRole="button"
                          onPress={() => void showDestination(destination).catch((error) => setActionError(errorMessage(error)))}>
                          <Text style={styles.text}>Try again</Text>
                        </Pressable>
                      ) : null}
                    </View>
                  ) : <CatalogLoading />}
                  {listing && error && <Text accessibilityRole="alert" style={styles.error}>{error}</Text>}
                </>
              }
            >
              {page ? (
                <CatalogPage
                  key={`${page.kind}:${page.id}`}
                  target={page}
                  data={data}
                  currentTrackId={player?.trackId ?? null}
                  isPlaying={player?.status === "playing"}
                  error={actionError}
                  covered={pageCovered}
                  backLabel={title}
                  onBack={closePage}
                  album={album}
                  onAlbum={(next) => setOpened(next != null && page != null ? { on: page, album: next } : null)}
                  onOpen={openPage}
                  onPlay={playTrack}
                  onPlayAll={(shuffle) => {
                    if (catalogVersion != null) {
                      runAction(() => tapeMobileClient.playView(catalogVersion, shuffle));
                    }
                  }}
                />
              ) : null}
            </PageLayers>
          </View>
        ) : null}
      </PageLayers>
      <CatalogMenu target={menu} onOpen={openPage} onClose={() => setMenu(null)} />
      {newTag && (
        <SheetFrame visible onClose={() => setNewTag(false)}>
          <NewTagView
            onBack={() => setNewTag(false)}
            onSubmit={(name) => {
              setNewTag(false);
              runAction(() => tapeMobileClient.createTag(name));
            }}
          />
        </SheetFrame>
      )}
      {!destination && snapshot && error && <Text accessibilityRole="alert" style={styles.error}>{error}</Text>}
    </View>
  );
}

function LibraryListing({
  listing, catalogVersion, scrollKey, localOnly, header, tag, scrollMemory, covered, currentTrackId,
  onPlay, runAction, onOpen, onMenu,
}: {
  listing: ListingData;
  catalogVersion: CatalogVersion;
  scrollKey: string;
  localOnly: boolean;
  header: LibraryViewDto["header"];
  tag: TagDto | undefined;
  scrollMemory: ScrollMemory;
  covered: boolean;
  currentTrackId: string | null;
  onPlay: (track: TrackRowDto) => void;
  runAction: (action: () => Promise<void>) => void;
  onOpen: (page: CatalogPageTarget) => void;
  /** A track's or an album's menu. */
  onMenu: (menu: MenuTarget) => void;
}) {
  const styles = useStyles();
  const [height, setHeight] = useState(100);
  const offset = useSharedValue(0);
  const lastRange = useRef<string | null>(null);
  const requestRange = (start: number, end: number) => {
    start = Math.max(0, start);
    end = Math.min(end, listing.totalCount);
    if (covered || start >= end ||
      (start >= listing.visibleStart && end <= listing.visibleEnd)) return;
    const key = `${catalogVersion}:${listing.visibleStart}:${listing.visibleEnd}:${start}:${end}`;
    if (lastRange.current === key) return;
    lastRange.current = key;
    runAction(async () => {
      try {
        await tapeMobileClient.dispatchLibrary({ kind: "setRange", version: catalogVersion, start, end });
      } catch (error) {
        lastRange.current = null;
        throw error;
      }
    });
  };
  const common = {
    scrollKey, scrollMemory, localOnly, topInset: height, scrollY: offset,
    onVisibleRangeChange: requestRange,
  };
  return (
    <View
      style={styles.catalog}
      pointerEvents={covered ? "none" : "auto"}
      accessibilityElementsHidden={covered}
      importantForAccessibility={covered ? "no-hide-descendants" : "auto"}
    >
      {listing.kind === "track" ? (
        <VirtualizedTrackList {...common} trackData={listing} currentTrackId={currentTrackId}
          onPlay={onPlay} onLongPress={(track, event) => onMenu(menuAt(trackSubject(track), event))} />
      ) : listing.kind === "album" ? (
        <AlbumsList {...common} albums={listing}
          onOpen={(album) => onOpen({ kind: "album", id: album.albumId, title: album.albumTitle })}
          onLongPress={(album, event) => onMenu(menuAt(albumSubject(album.albumId, album.albumTitle, album.artistName, album.artworkPath), event))} />
      ) : (
        <ArtistsList {...common} artists={listing}
          onOpen={(artist) => onOpen({ kind: "artist", id: artist.artistId, title: artist.artistName })}
          onLongPress={(artist, event) => onMenu(menuAt(artistSubject(artist.artistId, artist.artistName, artist.albumCount), event))} />
      )}
      <CollapsingCatalogTop offset={offset} height={height} onHeight={setHeight}>
        <CatalogHeading
          facts={`${plural(listing.totalCount, listing.kind)} · ${duration(header.durationSeconds)} · ${formatBytes(header.downloadedBytes)} on this phone`}
          tag={tag ?? null}
        >
          <PlayBar disabled={header.downloadedBytes === 0}
            onPlay={() => runAction(() => tapeMobileClient.playView(catalogVersion, false))}
            onShuffle={() => runAction(() => tapeMobileClient.playView(catalogVersion, true))} />
        </CatalogHeading>
      </CollapsingCatalogTop>
    </View>
  );
}

function CatalogLoading() {
  const colors = useColors();
  const styles = useStyles();
  return <View style={styles.centered}><ActivityIndicator color={colors.text} /></View>;
}
function duration(seconds: number) {
  const minutes = Math.floor(seconds / 60);
  return minutes >= 60 ? `${Math.floor(minutes / 60)}h ${minutes % 60}m` : `${minutes}m`;
}

/**
 * The button of the listing's sort and filter, and its menu. "Sort by": the
 * checked attribute shows its direction, and choosing it again reverses it
 * (`ascending` is null when the listing has no direction). "Show": the "only on
 * this phone" filter. `sort` is null for a listing that has no sort.
 */
type SortOption<T extends string = string> = {
  value: T;
  label: string;
  directionless?: boolean;
};

function trackSortOptions(sort: { attribute: TrackSortAttributeDto }[], tagged: boolean) {
  const year = sort.find(({ attribute }) => attribute === "year" || attribute === "albumYear")?.attribute ?? "year";
  const options = TRACK_SORTS.map((option) => option.value === "year" ? { ...option, value: year } : option);
  return tagged ? [TAG_ORDER_SORT, ...options] : options;
}

function bindSort<T extends string>(
  options: SortOption<T>[],
  apply: (attribute: T, ascending: boolean) => void,
) {
  return options.map((option) => ({
    ...option,
    apply: (ascending: boolean) => apply(option.value, ascending),
  }));
}

function SortFilterButton({
  sort,
  localOnly,
  onLocalOnly,
}: {
  sort: {
    options: (SortOption & { apply: (ascending: boolean) => void })[];
    keys: { attribute: string; ascending: boolean }[];
  } | null;
  localOnly: boolean;
  onLocalOnly: (localOnly: boolean) => void;
}) {
  const colors = useColors();
  const styles = useStyles();
  const rowStyles = usePopupMenuStyles();
  const button = useRef<ComponentRef<typeof Pressable>>(null);
  const [anchor, setAnchor] = useState<PopupAnchor | null>(null);
  const close = () => setAnchor(null);
  const open = () =>
    button.current?.measureInWindow((x, y, width, height) =>
      setAnchor({ x: x + width / 2, y: y + height }),
    );
  return (
    <>
      <Pressable
        ref={button}
        accessibilityRole="button"
        accessibilityLabel="Sort and filter"
        accessibilityState={{ selected: localOnly }}
        onPress={open}
        style={({ pressed }) => [styles.roundButton, pressed && styles.pressed]}
      >
        <SharedIcon name="sliders" size={18} />
        {localOnly && <View style={styles.filterDot} />}
      </Pressable>
      <PopupMenu anchor={anchor} align="right" onClose={close}>
        <ScrollView bounces={false} style={styles.sortList}>
          {sort && (
            <>
              <Text accessibilityRole="header" style={styles.sortHeading}>Sort by</Text>
              {sort.options.map((option) => {
                const index = sort.keys.findIndex(({ attribute }) => attribute === option.value);
                const key = sort.keys[index];
                const active = index === 0;
                return (
                  <Item
                    key={option.value}
                    accessibilityRole="button"
                    accessibilityState={{ selected: active }}
                    icon={active && <SharedIcon name="check" size={16} color={colors.accent} />}
                    text={option.label}
                    trailing={key != null && (
                      <Text style={[rowStyles.size, active ? styles.sortRankActive : styles.sortRank]}>
                        {option.directionless ? "" : key.ascending ? "↑" : "↓"}{index + 1}
                      </Text>
                    )}
                    onPress={() => {
                      close();
                      if (!active) option.apply(true);
                      else if (!option.directionless) option.apply(!key.ascending);
                    }}
                  />
                );
              })}
              <Separator />
            </>
          )}
          <Text accessibilityRole="header" style={styles.sortHeading}>Show</Text>
          <Item
            accessibilityRole="checkbox"
            accessibilityState={{ checked: localOnly }}
            icon={localOnly && <SharedIcon name="check" size={16} color={colors.accent} />}
            text="Only on this phone"
            onPress={() => {
              close();
              onLocalOnly(!localOnly);
            }}
          />
        </ScrollView>
      </PopupMenu>
    </>
  );
}
const useStyles = makeStyles((colors) => ({
  screen: { flex: 1, backgroundColor: colors.background },
  // It clips: the heading and the Play bar scroll up out of it, under the header.
  catalog: { flex: 1, minHeight: 0, overflow: "hidden" },
  centered: {
    flex: 1,
    alignItems: "center",
    justifyContent: "center",
    padding: 24,
  },
  text: { color: colors.text },
  routed: { ...StyleSheet.absoluteFill, backgroundColor: colors.background },
  // No rail here: the same margin on both sides, about 3 mm (19 pt at the
  // ~160 pt per inch of phones).
  home: { paddingHorizontal: 19, paddingBottom: 24, gap: 12 },
  row: { flexDirection: "row", alignItems: "center", gap: 12,
    minHeight: 52, borderBottomWidth: StyleSheet.hairlineWidth, borderColor: colors.line },
  rowLabel: { color: colors.text, fontSize: 18, fontWeight: "600" },
  rowGrow: { flex: 1 },
  // A tag without a picture: the desktop's "#", in its mono font.
  hash: { color: colors.faint, fontFamily: fonts.mono, fontSize: 28 },
  section: { flexDirection: "row", alignItems: "center", justifyContent: "space-between", marginTop: 12 },
  grid: { flexDirection: "row", flexWrap: "wrap", gap: GRID_GAP },
  square: { aspectRatio: 1, borderRadius: COVER_RADIUS, backgroundColor: colors.raised,
    overflow: "hidden", alignItems: "center", justifyContent: "center" },
  tileName: { color: colors.text, fontWeight: "600", marginTop: 5 },
  tileDetail: { color: colors.secondary, marginTop: 2 },
  // Its rim on the gutter: the header leaves room for a borderless 44 button.
  roundButton: {
    marginRight: 10,
    width: 36,
    height: 36,
    borderRadius: 18,
    borderWidth: 1,
    borderColor: colors.line,
    alignItems: "center",
    justifyContent: "center",
  },
  sortList: { flexGrow: 0, flexShrink: 1 },
  sortHeading: { color: colors.muted, fontSize: 12, paddingHorizontal: 16, paddingVertical: 6 },
  sortRank: { color: colors.faint },
  sortRankActive: { color: colors.accent, fontWeight: "700" },
  // On the rim, clear of the icon.
  filterDot: {
    position: "absolute",
    top: -1,
    right: -1,
    width: 10,
    height: 10,
    borderRadius: 5,
    borderWidth: 2,
    borderColor: colors.background,
    backgroundColor: colors.accent,
  },
  pressed: { opacity: 0.65 },
  error: { color: colors.error, fontSize: 12, padding: 10 },
}));
