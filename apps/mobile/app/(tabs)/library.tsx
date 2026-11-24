import { useCallback, useEffect, useRef, useState, type ComponentRef } from "react";
import { useLocalSearchParams } from "expo-router";
import { useSharedValue } from "react-native-reanimated";
import {
  ActivityIndicator,
  BackHandler,
  Modal,
  ScrollView,
  Pressable,
  StyleSheet,
  Text,
  useWindowDimensions,
  View,
} from "react-native";

import AlbumsList from "@/src/components/AlbumsList";
import ArtistsList from "@/src/components/ArtistsList";
import CatalogPage, {
  type CatalogPageTarget,
} from "@/src/components/CatalogPage";
import {
  DownloadsButton,
  FileActions,
  type ActionsTarget,
} from "@/src/components/Downloads";
import { NewTagSheet } from "@/src/components/TagSheets";
import { OverPage, UnderPage } from "@/src/components/PageLayer";
import { ScrollMemory } from "@/src/components/scrollMemory";
import PlayBar from "@/src/components/PlayBar";
import ScreenHeader from "@/src/components/ScreenHeader";
import SharedIcon from "@/src/components/SharedIcon";
import TagsList from "@/src/components/TagsList";
import CatalogHeading from "@/src/components/CatalogHeading";
import CatalogPager from "@/src/components/CatalogPager";
import {
  CATALOG_TOP,
  CollapsingCatalogTop,
  TAB_BAR_HEIGHT,
} from "@/src/components/CollapsingCatalog";
import { colors } from "@/src/components/theme";
import VirtualizedTrackList from "@/src/components/VirtualizedTrackList";
import { tagScope, tapeMobileClient } from "@/src/tape/client";
import { useTabFocus } from "@/src/tape/useTabFocus";
import { formatBytes } from "@/src/tape/downloads";
import { plural } from "@/src/tape/format";
import { errorMessage, useAppSnapshot } from "@/src/tape/useAppSnapshot";
import type {
  AlbumRowDto,
  ArtistRowDto,
  AlbumDataDto,
  ArtistDataDto,
  TrackDataDto,
  TrackRowDto,
} from "@/src/tape/types";

const GROUPS = [
  { kind: "tags", label: "Tags" },
  { kind: "track", label: "Songs" },
  { kind: "album", label: "Albums" },
  { kind: "artist", label: "Artists" },
] as const;

/** A tag's own order of its songs: it has no direction. */
const TAG_ORDER_SORT = { value: "tagOrder", label: "Order", directionless: true };
const TRACK_SORTS = [
  { value: "artist", label: "Artist" },
  { value: "title", label: "Title" },
  { value: "album", label: "Album" },
  { value: "year", label: "Year" },
  { value: "duration", label: "Duration" },
];
const ALBUM_SORTS = [
  { value: "title", label: "Title" },
  { value: "artist", label: "Artist" },
  { value: "year", label: "Year" },
];

type LibraryTab = (typeof GROUPS)[number]["kind"];
type Listings = {
  /** The selected tags and the "Only on this phone" filter the listings were read under. */
  key: string;
  album?: AlbumDataDto;
  artist?: ArtistDataDto;
  track?: TrackDataDto;
};

export default function LibraryScreen() {
  const { browse } = useLocalSearchParams<{ browse?: string }>();
  const app = useAppSnapshot();
  const snapshot = app.state?.state === "home" ? app.state.app : null;
  const data = snapshot?.library.data;
  // The listing the core shows, which asks for its rows as the user scrolls.
  const listingData =
    data?.kind === "track" || data?.kind === "album" || data?.kind === "artist"
      ? data
      : null;
  const [actionError, setActionError] = useState<string | null>(null);
  const [activeTab, setActiveTab] = useState<LibraryTab>("tags");
  // The scroll offset of each list: the one shown moves the heading and the
  // Play bar up with its rows.
  const tagsY = useSharedValue(0);
  const songsY = useSharedValue(0);
  const albumsY = useSharedValue(0);
  const artistsY = useSharedValue(0);
  // Where the pager is, in pages: the top of the Library goes from one list's
  // collapse to the next's as it is swiped.
  const pagerPage = useSharedValue(0);
  // A drag along a rail: the pager keeps still meanwhile.
  const [scrubbing, setScrubbing] = useState(false);
  // Where each listing was left: coming back to it (another tag selection,
  // another tab) puts it there.
  const [scrollMemory] = useState(() => new ScrollMemory());
  const followCore = useRef(false);
  // Whoever changes the selected tags or the "Only on this phone" filter, the
  // listings kept for the other pages of the old selection are not shown under
  // the new one. A snapshot is kept under the filter it carries.
  const selectedTags = (snapshot?.tags.tags ?? [])
    .filter((tag) => tag.selected)
    .map((tag) => tag.id)
    .join(",");
  const cacheKey = `${selectedTags}|${snapshot?.library.localOnly ?? false}`;
  const [kept, setListings] = useState<Listings>({ key: "" });
  const listings = kept.key === cacheKey ? kept : { key: cacheKey };
  useEffect(() => {
    if (
      data?.kind === "track" ||
      data?.kind === "album" ||
      data?.kind === "artist"
    ) {
      // Keep the last native snapshot for adjacent pages and their scroll positions.
      // eslint-disable-next-line react-hooks/set-state-in-effect
      setListings((previous) => ({
        ...(previous.key === cacheKey ? previous : {}),
        key: cacheKey,
        [data.kind]: data,
      }));
    }
  }, [data, cacheKey]);
  // A list that is not there (its listing is loading) is at the top: the top of
  // the Library must not keep the offset of what was there before.
  const songsLoaded = data?.kind === "track" || listings.track != null;
  const albumsLoaded = data?.kind === "album" || listings.album != null;
  const artistsLoaded = data?.kind === "artist" || listings.artist != null;
  useEffect(() => {
    if (!songsLoaded) songsY.set(0);
    if (!albumsLoaded) albumsY.set(0);
    if (!artistsLoaded) artistsY.set(0);
  }, [songsLoaded, albumsLoaded, artistsLoaded, songsY, albumsY, artistsY]);
  const [actions, setActions] = useState<ActionsTarget | null>(null);
  const [newTag, setNewTag] = useState(false);
  const [page, setPage] = useState<CatalogPageTarget | null>(null);
  const currentGroup =
    snapshot?.library.header.groups.find((g) => g.selected)?.kind ?? "track";
  // After a tag tap the core restores the listing that selection last showed, and
  // the tab follows it; the user's own tab choice turns following off.
  useEffect(() => {
    if (followCore.current && activeTab !== "tags") {
      setActiveTab(currentGroup);
    }
  }, [currentGroup, activeTab]);
  // Home sends a tag here: its listing is shown, whichever tab was open, and
  // the tab follows the core from then on, as after a tap on the Tags tab.
  const browsed = useRef<string | undefined>(undefined);
  useEffect(() => {
    if (browse == null || browse === browsed.current) return;
    browsed.current = browse;
    followCore.current = true;
    setActiveTab(currentGroup);
  }, [browse, currentGroup]);
  const runAction = useCallback((action: () => Promise<void>) => {
    setActionError(null);
    action().catch((e) => setActionError(errorMessage(e)));
  }, []);
  const chooseTab = useCallback(
    (tab: LibraryTab) => {
      followCore.current = false;
      setActiveTab(tab);
      if (tab !== "tags") {
        runAction(() => tapeMobileClient.setLibraryGroupBy(tab));
      }
    },
    [runAction],
  );
  const swipeTab = useCallback(
    (index: number) => chooseTab(GROUPS[index].kind),
    [chooseTab],
  );
  const selectTags = useCallback(async (ids: string[] | null) => {
    setActionError(null);
    try {
      await tapeMobileClient.setSelectedTags(ids);
    } catch (e) {
      setActionError(errorMessage(e));
      throw e;
    }
  }, []);
  const toggleLocalOnly = useCallback(async (localOnly: boolean) => {
    setActionError(null);
    try {
      await tapeMobileClient.setLocalOnly(localOnly);
    } catch (e) {
      setActionError(errorMessage(e));
    }
  }, []);
  // Small libraries need no placeholders. Large ones request a window as they scroll.
  // The core sends at most MAX_ROWS (1024) rows in one view: keep this the same.
  useEffect(() => {
    if (
      listingData &&
      listingData.totalCount <= 1024 &&
      listingData.visibleEnd < listingData.totalCount
    ) {
      tapeMobileClient
        .setLibraryVisibleRange(0, listingData.totalCount)
        .catch((e) => setActionError(errorMessage(e)));
    }
  }, [listingData]);
  // The last window asked for, and the listing it was asked of: the same rows
  // of another listing (another sort, another selection) are asked for again.
  const lastRange = useRef<{ id: string; start: number; end: number } | null>(null);
  const listingId = listingData
    ? `${cacheKey}|${listingData.kind}|${
        listingData.kind === "artist"
          ? ""
          : `${listingData.sortAttribute}${listingData.sortAscending}`
      }`
    : null;
  const requestRange = useCallback(
    (start: number, end: number) => {
      // Only the listing shown asks, and not while a page covers it: the core
      // then shows another view, or is about to.
      if (!listingData || listingId == null || listingData.kind !== activeTab || page)
        return;
      start = Math.max(0, start);
      end = Math.min(end, listingData.totalCount);
      if (start >= listingData.visibleStart && end <= listingData.visibleEnd)
        return;
      const last = lastRange.current;
      if (last?.id === listingId && last.start === start && last.end === end)
        return;
      lastRange.current = { id: listingId, start, end };
      runAction(() => tapeMobileClient.setLibraryVisibleRange(start, end));
    },
    [listingData, listingId, activeTab, page, runAction],
  );
  const closePage = useCallback(() => {
    setPage(null);
    runAction(() => tapeMobileClient.closePage());
  }, [runAction]);
  const pageRef = useRef(page);
  useEffect(() => {
    pageRef.current = page;
  }, [page]);
  // A screen over the tabs only covers this one, which keeps its page; another
  // tab closes it.
  const focus = useTabFocus(() => {
    if (pageRef.current) closePage();
  });
  const focused = focus === "here";
  useEffect(() => {
    if (!focused || page == null) return;
    const back = BackHandler.addEventListener("hardwareBackPress", () => {
      closePage();
      return true;
    });
    return () => back.remove();
  }, [closePage, focused, page]);
  const openAlbum = (album: AlbumRowDto) => {
    setPage({ kind: "album", id: album.albumId, title: album.albumTitle });
    runAction(() => tapeMobileClient.showAlbum(album.albumId));
  };
  const openArtist = (artist: ArtistRowDto) => {
    setPage({ kind: "artist", id: artist.artistId, title: artist.artistName });
    runAction(() => tapeMobileClient.showArtist(artist.artistId));
  };
  const playTrack = useCallback(
    (track: TrackRowDto) =>
      runAction(() => tapeMobileClient.playTrack(track.id)),
    [runAction],
  );
  const trackActions = useCallback(
    (track: TrackRowDto) =>
      setActions({ scope: { kind: "track", id: track.id }, name: track.title }),
    [],
  );
  const error = actionError ?? snapshot?.status.lastError ?? app.error;
  const player = snapshot?.player ?? null;
  if (!snapshot)
    return (
      <View style={styles.screen}>
        <ScreenHeader title="All music" />
        <View style={styles.centered}>
          {app.error ? (
            <>
              <Text accessibilityRole="alert" style={styles.error}>
                {app.error}
              </Text>
              <Pressable onPress={app.refresh}>
                <Text style={styles.text}>Try again</Text>
              </Pressable>
            </>
          ) : (
            <ActivityIndicator color="#F4F7F5" />
          )}
        </View>
      </View>
    );
  const tags = snapshot.tags;
  const selected = tags.hasActiveFilter
    ? tags.tags.filter((t) => t.selected)
    : [];
  const title = selected.length
    ? selected.map((t) => t.name).join(" + ")
    : "All music";
  const header = snapshot.library.header;
  const localOnly = snapshot.library.localOnly;
  const albumListing = data?.kind === "album" ? data : listings.album;
  const artistListing = data?.kind === "artist" ? data : listings.artist;
  const songListing = data?.kind === "track" ? data : listings.track;
  const shownListing =
    activeTab === "artist"
      ? artistListing
      : activeTab === "album"
        ? albumListing
        : songListing;
  // A listing is scrolled where it was left for each tag selection, filter and sort.
  const scrollKey = (kind: string, sort: string) => `${cacheKey}|${kind}|${sort}`;
  const sortMenu =
    activeTab === "track" && songListing
      ? {
          options: selected.length === 1 ? [TAG_ORDER_SORT, ...TRACK_SORTS] : TRACK_SORTS,
          attribute: songListing.sortAttribute,
          ascending: songListing.sortAscending,
        }
      : activeTab === "album" && albumListing
        ? // The core lists albums in one direction only.
          { options: ALBUM_SORTS, attribute: albumListing.sortAttribute, ascending: null }
        : null;
  const count =
    activeTab === "tags" ? tags.tags.length : (shownListing?.totalCount ?? 0);
  const noun =
    activeTab === "track" ? "song" : activeTab === "tags" ? "tag" : activeTab;
  const playable = header.downloadedBytes > 0;
  return (
    <View style={styles.screen}>
      <UnderPage covered={page != null}>
      <ScreenHeader
        title={title}
        trailing={
          <>
            {/* It shows only while downloads run, and keeps its sheet open after. */}
            <DownloadsButton />
            {/* The tags have no sort or filter. */}
            {activeTab !== "tags" && (
              <SortFilterButton
                sort={
                  sortMenu && {
                    ...sortMenu,
                    onSort: (attribute, ascending) =>
                      runAction(() =>
                        tapeMobileClient.setLibrarySort(
                          activeTab,
                          attribute,
                          ascending,
                        ),
                      ),
                  }
                }
                localOnly={localOnly}
                onLocalOnly={(next) => void toggleLocalOnly(next)}
              />
            )}
          </>
        }
      />
      <View style={styles.catalog}>
        <CatalogPager
          index={GROUPS.findIndex((group) => group.kind === activeTab)}
          onChange={swipeTab}
          page={pagerPage}
          scrollEnabled={!scrubbing}
        >
          <TagsList
            tags={tags.tags}
            onSelect={selectTags}
            onOpenCatalog={() => {
              followCore.current = true;
              setActiveTab(currentGroup);
            }}
            onNewTag={() => setNewTag(true)}
            topInset={CATALOG_TOP}
            scrollY={tagsY}
            onLongPress={(tag) =>
              setActions({ scope: tagScope(tag.id), name: tag.name, tag })
            }
          />
          {songListing ? (
            <VirtualizedTrackList
              trackData={songListing}
              scrollKey={scrollKey("track", `${songListing.sortAttribute}${songListing.sortAscending}`)}
              scrollMemory={scrollMemory}
              localOnly={localOnly}
              currentTrackId={player?.trackId ?? null}
              onPlay={playTrack}
              topInset={CATALOG_TOP}
              scrollY={songsY}
              onScrub={setScrubbing}
              onLongPress={trackActions}
              onVisibleRangeChange={(start, end) => {
                if (activeTab === "track") requestRange(start, end);
              }}
            />
          ) : (
            <CatalogLoading />
          )}
          {albumListing ? (
            <AlbumsList
              albums={albumListing}
              scrollKey={scrollKey("album", `${albumListing.sortAttribute}${albumListing.sortAscending}`)}
              scrollMemory={scrollMemory}
              localOnly={localOnly}
              onVisibleRangeChange={(start, end) => {
                if (activeTab === "album") requestRange(start, end);
              }}
              topInset={CATALOG_TOP}
              scrollY={albumsY}
              onScrub={setScrubbing}
              onOpen={openAlbum}
              onLongPress={(album) =>
                setActions({
                  scope: { kind: "album", id: album.albumId },
                  name: album.albumTitle,
                })
              }
            />
          ) : (
            <CatalogLoading />
          )}
          {artistListing ? (
            <ArtistsList
              artists={artistListing}
              scrollKey={scrollKey("artist", "")}
              scrollMemory={scrollMemory}
              localOnly={localOnly}
              onVisibleRangeChange={(start, end) => {
                if (activeTab === "artist") requestRange(start, end);
              }}
              topInset={CATALOG_TOP}
              scrollY={artistsY}
              onScrub={setScrubbing}
              onOpen={openArtist}
              onLongPress={(artist) =>
                setActions({
                  scope: { kind: "artist", id: artist.artistId },
                  name: artist.artistName,
                })
              }
            />
          ) : (
            <CatalogLoading />
          )}
        </CatalogPager>
        <CollapsingCatalogTop offsets={[tagsY, songsY, albumsY, artistsY]} page={pagerPage}>
          <CatalogHeading
            subtitle={
              plural(count, noun) +
              (activeTab !== "tags"
                ? ` · ${duration(header.durationSeconds)} · ${formatBytes(header.downloadedBytes)} on this phone`
                : "")
            }
            description={selected.length === 1 ? selected[0].description : null}
            artworkPath={selected.length === 1 ? selected[0].imageUri || undefined : undefined}
            trailing={
              selected.length > 0 && (
                <Pressable
                  accessibilityRole="button"
                  accessibilityLabel="Clear tags"
                  onPress={() => void selectTags(null).catch(() => {})}
                  style={({ pressed }) => [
                    styles.clearButton,
                    pressed && styles.pressed,
                  ]}
                >
                  <SharedIcon name="close" size={14} color={colors.text} />
                </Pressable>
              )
            }
          />
          <PlayBar
            disabled={!playable}
            onPlay={() => runAction(() => tapeMobileClient.playView(false))}
            onShuffle={() => runAction(() => tapeMobileClient.playView(true))}
          />
          <View accessibilityRole="tablist" style={styles.tabs}>
            {GROUPS.map((g) => {
              const active = activeTab === g.kind;
              const badge = g.kind === "tags" ? selected.length : 0;
              return (
                <Pressable
                  key={g.kind}
                  accessibilityRole="tab"
                  accessibilityLabel={
                    badge ? `${g.label}, ${badge} selected` : g.label
                  }
                  accessibilityState={{ selected: active }}
                  onPress={() => chooseTab(g.kind)}
                  style={styles.tab}
                >
                  <View style={styles.tabLabel}>
                    <Text style={[styles.tabText, active && styles.activeText]}>
                      {g.label}
                    </Text>
                    {badge > 0 && (
                      <View style={styles.tabBadge}>
                        <Text style={styles.tabBadgeText}>{badge}</Text>
                      </View>
                    )}
                    {active && <View style={styles.indicator} />}
                  </View>
                </Pressable>
              );
            })}
          </View>
        </CollapsingCatalogTop>
      </View>
      {error && (
        <Text accessibilityRole="alert" style={styles.error}>
          {error}
        </Text>
      )}
      </UnderPage>
      {/* The page opens over the lists, which keep their scroll for the way back. */}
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
            backLabel="Library"
            onBack={closePage}
            onPlay={playTrack}
            onPlayAll={(shuffle) => runAction(() => tapeMobileClient.playView(shuffle))}
          />
        </OverPage>
      )}
      <FileActions target={actions} onClose={() => setActions(null)} />
      <NewTagSheet visible={newTag} onClose={() => setNewTag(false)} />
    </View>
  );
}
function CatalogLoading() {
  return (
    <View style={styles.centered}>
      <ActivityIndicator color="#F4F7F5" />
    </View>
  );
}
function duration(seconds: number) {
  const minutes = Math.floor(seconds / 60);
  return minutes >= 60
    ? `${Math.floor(minutes / 60)}h ${minutes % 60}m`
    : `${minutes}m`;
}
/**
 * The button of the listing's sort and filter, and its menu. "Sort by": the
 * checked attribute shows its direction, and choosing it again reverses it
 * (`ascending` is null when the listing has no direction). "Show": the "only on
 * this phone" filter. `sort` is null for a listing that has no sort.
 */
function SortFilterButton({
  sort,
  localOnly,
  onLocalOnly,
}: {
  sort: {
    options: { value: string; label: string; directionless?: boolean }[];
    attribute: string;
    ascending: boolean | null;
    onSort: (attribute: string, ascending: boolean) => void;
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
                        if (!active) sort.onSort(option.value, true);
                        else if (sort.ascending != null && !option.directionless)
                          sort.onSort(option.value, !sort.ascending);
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
  clearButton: {
    width: 30,
    height: 30,
    borderRadius: 15,
    backgroundColor: colors.raised,
    alignItems: "center",
    justifyContent: "center",
  },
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
  tabs: {
    height: TAB_BAR_HEIGHT,
    flexDirection: "row",
    paddingHorizontal: 4,
    borderBottomWidth: StyleSheet.hairlineWidth,
    borderBottomColor: colors.line,
  },
  tab: { flex: 1, alignItems: "center", minHeight: 44 },
  tabLabel: {
    flexDirection: "row",
    alignItems: "center",
    gap: 5,
    height: 44,
    paddingHorizontal: 2,
  },
  tabText: { fontSize: 14, fontWeight: "600", color: colors.muted },
  activeText: { color: colors.text },
  tabBadge: {
    minWidth: 18,
    height: 18,
    borderRadius: 9,
    paddingHorizontal: 5,
    backgroundColor: colors.accent,
    alignItems: "center",
    justifyContent: "center",
  },
  tabBadgeText: { color: colors.onAccent, fontSize: 11, fontWeight: "700" },
  indicator: {
    position: "absolute",
    left: 0,
    right: 0,
    bottom: 0,
    height: 3,
    borderTopLeftRadius: 3,
    borderTopRightRadius: 3,
    backgroundColor: colors.accent,
  },
  error: { color: colors.error, fontSize: 12, padding: 10 },
});
