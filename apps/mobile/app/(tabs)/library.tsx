import type { AlbumSortAttributeDto, CatalogVersion, TrackSortAttributeDto } from "tape-mobile-bridge";
import { useCallback, useEffect, useRef, useState, type ComponentRef } from "react";
import { useLocalSearchParams } from "expo-router";
import Animated, { SlideInRight, SlideOutRight, useSharedValue } from "react-native-reanimated";
import {
  ActivityIndicator, BackHandler, Image, Modal, PixelRatio, Pressable, ScrollView, StyleSheet,
  Text, useWindowDimensions, View,
} from "react-native";

import AlbumsList from "@/src/components/AlbumsList";
import ArtistsList from "@/src/components/ArtistsList";
import CatalogPage, { type CatalogPageTarget } from "@/src/components/CatalogPage";
import { DownloadsButton, FileActions, type ActionsTarget } from "@/src/components/Downloads";
import { OverPage, UnderPage } from "@/src/components/PageLayer";
import { ScrollMemory } from "@/src/components/scrollMemory";
import PlayBar from "@/src/components/PlayBar";
import ScreenHeader from "@/src/components/ScreenHeader";
import SharedIcon from "@/src/components/SharedIcon";
import CatalogHeading from "@/src/components/CatalogHeading";
import { CollapsingCatalogTop } from "@/src/components/CollapsingCatalog";
import { COVER_RADIUS, GRID_GAP, GRID_GUTTER } from "@/src/components/albumGrid";
import { RAIL_WIDTH } from "@/src/components/Rail";
import { SheetFrame } from "@/src/components/Sheet";
import { TextEntryView } from "@/src/components/TagSheets";
import { colors } from "@/src/components/theme";
import VirtualizedTrackList from "@/src/components/VirtualizedTrackList";
import { tagScope, tapeMobileClient } from "@/src/tape/client";
import { useTabFocus } from "@/src/tape/useTabFocus";
import { formatBytes } from "@/src/tape/downloads";
import { plural } from "@/src/tape/format";
import { MAX_TAG_NAME_CHARS } from "@/src/tape/tags";
import { errorMessage, imageUri, useAppSnapshot } from "@/src/tape/useAppSnapshot";
import type { LibraryDataDto, LibraryViewDto, TagDto, TrackRowDto } from "@/src/tape/types";

const GROUPS = [
  { kind: "track", label: "Tracks" },
  { kind: "album", label: "Albums" },
  { kind: "artist", label: "Artists" },
] as const;
type Group = (typeof GROUPS)[number]["kind"];
type Destination = { kind: Group } | { kind: "tag"; id: string };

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
  const { browse, tagId } = useLocalSearchParams<{ browse?: string; tagId?: string }>();
  const app = useAppSnapshot();
  const snapshot = app.state?.state === "home" ? app.state.app : null;
  const [destination, setDestination] = useState<Destination | null>(null);
  const [page, setPage] = useState<CatalogPageTarget | null>(null);
  const [actions, setActions] = useState<ActionsTarget | null>(null);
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
    if (actions != null) setActions(null);
    if (newTag) setNewTag(false);
    scrollMemory.clear();
  }
  const localOnly = snapshot?.library.localOnly ?? false;
  const catalogVersion = snapshot?.library.version ?? null;
  const scrollKey = snapshot?.library.scrollKey ?? null;
  const open = useCallback((next: Destination) => {
    setPage(null);
    setDestination(next);
    runAction(() => tapeMobileClient.dispatchLibrary(next.kind === "tag"
      ? { kind: "showTag", tagId: next.id }
      : { kind: "showGroup", group: next.kind }));
  }, [runAction]);
  const seenBrowse = useRef<string | undefined>(undefined);
  useEffect(() => {
    if (!ready || !browse || !tagId || browse === seenBrowse.current) return;
    seenBrowse.current = browse;
    // A Home shortcut opens the same destination as tapping the tile.
    open({ kind: "tag", id: tagId });
  }, [ready, browse, tagId, open]);
  const closePage = useCallback(() => {
    setPage(null);
    runAction(() => tapeMobileClient.closePage());
  }, [runAction]);
  const focus = useTabFocus(() => {
    if (page) closePage();
  });
  const back = useCallback(() => {
    setDestination(null);
    setActionError(null);
  }, []);
  useEffect(() => {
    if (focus !== "here" || !destination) return;
    const subscription = BackHandler.addEventListener("hardwareBackPress", () => {
      if (page) closePage();
      else back();
      return true;
    });
    return () => subscription.remove();
  }, [focus, destination, page, closePage, back]);

  const data = snapshot?.library.data;
  const tags = snapshot?.tags.tags ?? [];
  const tag = destination?.kind === "tag" ? tags.find((tag) => tag.id === destination.id) : undefined;
  const title = destination?.kind === "tag" ? tag?.name ?? "Tag" :
    GROUPS.find((group) => group.kind === destination?.kind)?.label ?? "Library";
  const listingTags = snapshot?.library.listingTags;
  // Validate against the listing's own identity. Tag metadata and rows can arrive in separate patches.
  const listing = destination?.kind === "tag"
    ? data?.kind === "track" && listingTags?.length === 1 && listingTags[0] === destination.id
      ? data : null
    : destination && listingTags === null && data?.kind === destination.kind ? data : null;
  const destinationKey = destination?.kind === "tag" ? `tag:${destination.id}` : destination?.kind;
  const error = actionError ?? snapshot?.status.lastError ?? app.error;
  const player = snapshot?.player;
  const playTrack = (track: TrackRowDto) => runAction(() => tapeMobileClient.playTrack(track.id));
  const tagActions = (tag: TagDto) => setActions({ scope: tagScope(tag.id), name: tag.name, tag });

  return (
    <View style={styles.screen}>
      <UnderPage covered={destination != null}>
        <ScreenHeader title="Library" trailing={<DownloadsButton />} />
        {snapshot ? (
          <ScrollView contentContainerStyle={styles.home}>
            <View>
              {GROUPS.map((group) => (
                <Pressable key={group.kind} accessibilityRole="button"
                  onPress={() => open({ kind: group.kind })}
                  style={({ pressed }) => [styles.row, pressed && styles.pressed]}>
                  <Text style={styles.rowLabel}>{group.label}</Text>
                  <SharedIcon name="chevron" size={18} color={colors.secondary} />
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
                    onLongPress={() => tagActions(tag)}
                    style={({ pressed }) => [{ width: tileWidth }, pressed && styles.pressed]}>
                    <View style={styles.square}>
                      {uri ? <Image source={{ uri }} style={StyleSheet.absoluteFill} /> :
                        <Text style={styles.rowLabel}>#</Text>}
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
      </UnderPage>

      {destination && (
        <Animated.View key={destinationKey} entering={SlideInRight.duration(240)} exiting={SlideOutRight.duration(200)}
          style={styles.routed}>
          <UnderPage covered={page != null}>
            <ScreenHeader title={title} onBack={back} backLabel="Library"
              trailing={<><DownloadsButton />{listing && catalogVersion != null && <SortFilterButton
                sort={listing.kind === "track" ? {
                  options: bindSort(tag ? [TAG_ORDER_SORT, ...TRACK_SORTS] : TRACK_SORTS,
                    (attribute, ascending) => runAction(() => tapeMobileClient.dispatchLibrary({ kind: "sortTracks", version: catalogVersion, attribute, ascending }))),
                  attribute: listing.sortAttribute,
                  ascending: listing.sortAscending,
                } : listing.kind === "album" ? {
                  options: bindSort(ALBUM_SORTS, (attribute, ascending) =>
                    runAction(() => tapeMobileClient.dispatchLibrary({ kind: "sortAlbums", version: catalogVersion, attribute, ascending }))),
                  attribute: listing.sortAttribute,
                  ascending: listing.sortAscending,
                } : null}
                localOnly={localOnly}
                onLocalOnly={(next) => runAction(() => tapeMobileClient.dispatchLibrary({ kind: "setLocalOnly", localOnly: next }))}
              />}</>}
            />
            {listing && snapshot && catalogVersion != null && scrollKey != null ? (
              <LibraryListing
                key={destinationKey}
                listing={listing}
                catalogVersion={catalogVersion}
                scrollKey={scrollKey}
                localOnly={localOnly}
                header={snapshot.library.header}
                tag={tag}
                scrollMemory={scrollMemory}
                covered={page != null || focus !== "here"}
                currentTrackId={player?.trackId ?? null}
                onPlay={playTrack}
                runAction={runAction}
                onOpen={(next) => {
                  setPage(next);
                  runAction(() => next.kind === "album" ? tapeMobileClient.showAlbum(next.id) : tapeMobileClient.showArtist(next.id));
                }}
                onActions={setActions}
              />
            ) : page ? null : actionError || (destination.kind === "tag" && snapshot && !tag) ? (
              <View style={styles.centered}>
                <Text accessibilityRole="alert" style={styles.error}>{actionError ?? "This tag is no longer available."}</Text>
                {tag || destination.kind !== "tag" ? (
                  <Pressable accessibilityRole="button" onPress={() => open(destination)}>
                    <Text style={styles.text}>Try again</Text>
                  </Pressable>
                ) : null}
              </View>
            ) : <CatalogLoading />}
            {listing && error && <Text accessibilityRole="alert" style={styles.error}>{error}</Text>}
          </UnderPage>
          {page && (
            <OverPage>
              <CatalogPage
                key={`${page.kind}:${page.id}`}
                target={page}
                data={data}
                currentTrackId={player?.trackId ?? null}
                isPlaying={player?.status === "playing"}
                error={actionError}
                covered={focus === "covered"}
                backLabel={title}
                onBack={closePage}
                onPlay={playTrack}
                onPlayAll={(shuffle) => {
                  if (catalogVersion != null) {
                    runAction(() => tapeMobileClient.playView(catalogVersion, shuffle));
                  }
                }}
              />
            </OverPage>
          )}
        </Animated.View>
      )}
      <FileActions target={actions} onClose={() => setActions(null)} />
      {newTag && (
        <SheetFrame visible onClose={() => setNewTag(false)}>
          <TextEntryView title="New tag" placeholder="Tag name" submitLabel="Create"
            maxLength={MAX_TAG_NAME_CHARS}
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
  onPlay, runAction, onOpen, onActions,
}: {
  listing: Extract<LibraryDataDto, { kind: Group }>;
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
  onActions: (target: ActionsTarget) => void;
}) {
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
    <View style={styles.catalog}>
      {listing.kind === "track" ? (
        <VirtualizedTrackList {...common} trackData={listing} currentTrackId={currentTrackId}
          onPlay={onPlay} onLongPress={(track) => onActions({ scope: { kind: "track", id: track.id }, name: track.title })} />
      ) : listing.kind === "album" ? (
        <AlbumsList {...common} albums={listing}
          onOpen={(album) => onOpen({ kind: "album", id: album.albumId, title: album.albumTitle })}
          onLongPress={(album) => onActions({ scope: { kind: "album", id: album.albumId }, name: album.albumTitle })} />
      ) : (
        <ArtistsList {...common} artists={listing}
          onOpen={(artist) => onOpen({ kind: "artist", id: artist.artistId, title: artist.artistName })}
          onLongPress={(artist) => onActions({ scope: { kind: "artist", id: artist.artistId }, name: artist.artistName })} />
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
    attribute: string;
    ascending: boolean | null;
  } | null;
  localOnly: boolean;
  onLocalOnly: (localOnly: boolean) => void;
}) {
  const button = useRef<ComponentRef<typeof Pressable>>(null);
  const { width, height } = useWindowDimensions();
  const [anchor, setAnchor] = useState<{ top: number; right: number } | null>(
    null,
  );
  const open = () =>
    button.current?.measureInWindow((x, y, w, h) =>
      setAnchor({ top: y + h + 6, right: width - (x + w) }),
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
        <SharedIcon name="sliders" size={18} color={colors.text} />
        {localOnly && <View style={styles.filterDot} />}
      </Pressable>
      <Modal transparent visible={anchor != null} onRequestClose={() => setAnchor(null)}>
        <Pressable
          accessibilityLabel="Close sort and filter menu"
          style={StyleSheet.absoluteFill}
          onPress={() => setAnchor(null)}
        />
        {anchor && (
          // Scrolls where the screen ends before it does.
          <ScrollView
            bounces={false}
            style={[styles.menu, anchor, { maxHeight: height - anchor.top - MENU_MARGIN }]}
          >
            {sort && (
              <>
                <Text style={styles.menuHeader}>Sort by</Text>
                {sort.options.map((option) => {
                  const active = option.value === sort.attribute;
                  return (
                    <Pressable
                      key={option.value}
                      accessibilityRole="button"
                      accessibilityState={{ selected: active }}
                      onPress={() => {
                        setAnchor(null);
                        if (!active) option.apply(true);
                        else if (sort.ascending != null && !option.directionless)
                          option.apply(!sort.ascending);
                      }}
                      style={({ pressed }) => [
                        styles.menuRow,
                        pressed && styles.pressed,
                      ]}
                    >
                      <View style={styles.menuCheck}>
                        {active && (
                          <SharedIcon name="check" size={16} color={colors.accent} />
                        )}
                      </View>
                      <Text style={styles.menuLabel}>{option.label}</Text>
                      {active && sort.ascending != null && !option.directionless && (
                        <Text style={styles.menuDirection}>
                          {sort.ascending ? "↑" : "↓"}
                        </Text>
                      )}
                    </Pressable>
                  );
                })}
                <View style={styles.menuSeparator} />
              </>
            )}
            <Text style={styles.menuHeader}>Show</Text>
            <Pressable
              accessibilityRole="checkbox"
              accessibilityState={{ checked: localOnly }}
              onPress={() => {
                setAnchor(null);
                onLocalOnly(!localOnly);
              }}
              style={({ pressed }) => [styles.menuRow, pressed && styles.pressed]}
            >
              <View style={styles.menuCheck}>
                {localOnly && (
                  <SharedIcon name="check" size={16} color={colors.accent} />
                )}
              </View>
              <Text style={styles.menuLabel}>Only on this phone</Text>
            </Pressable>
          </ScrollView>
        )}
      </Modal>
    </>
  );
}
/** The room the sort and filter menu leaves under it, at least. */
const MENU_MARGIN = 24;
const styles = StyleSheet.create({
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
  home: { paddingLeft: GRID_GUTTER, paddingRight: RAIL_WIDTH, paddingBottom: 24, gap: 12 },
  row: { flexDirection: "row", alignItems: "center", justifyContent: "space-between",
    minHeight: 52, borderBottomWidth: StyleSheet.hairlineWidth, borderColor: colors.line },
  rowLabel: { color: colors.text, fontSize: 18, fontWeight: "600" },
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
  menu: {
    position: "absolute",
    minWidth: 190,
    paddingVertical: 6,
    borderRadius: 12,
    borderWidth: 1,
    borderColor: colors.line,
    backgroundColor: colors.raised,
  },
  menuHeader: {
    color: colors.muted,
    fontSize: 12,
    paddingHorizontal: 14,
    paddingVertical: 6,
  },
  menuRow: {
    flexDirection: "row",
    alignItems: "center",
    gap: 8,
    height: 44,
    paddingHorizontal: 14,
  },
  menuSeparator: {
    height: StyleSheet.hairlineWidth,
    marginVertical: 6,
    backgroundColor: colors.line,
  },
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
  menuCheck: { width: 16 },
  menuLabel: { flex: 1, color: colors.text, fontSize: 15 },
  menuDirection: { color: colors.accent, fontSize: 16, fontWeight: "700" },
  pressed: { opacity: 0.65 },
  error: { color: colors.error, fontSize: 12, padding: 10 },
});
