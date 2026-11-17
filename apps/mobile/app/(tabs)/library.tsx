import { useCallback, useEffect, useRef, useState, type ComponentRef } from "react";
import { useFocusEffect, useRouter } from "expo-router";
import { Image } from "expo-image";
import {
  ActivityIndicator,
  BackHandler,
  Modal,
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
import PlayerBar from "@/src/components/PlayerBar";
import Pill from "@/src/components/Pill";
import SharedIcon from "@/src/components/SharedIcon";
import TagsList from "@/src/components/TagsList";
import CatalogPager from "@/src/components/CatalogPager";
import { colors } from "@/src/components/theme";
import VirtualizedTrackList from "@/src/components/VirtualizedTrackList";
import { tagScope, tapeMobileClient } from "@/src/tape/client";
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
  album?: AlbumDataDto;
  artist?: ArtistDataDto;
  track?: TrackDataDto;
};

export default function LibraryScreen() {
  const router = useRouter();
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
  const followCore = useRef(false);
  const [listings, setListings] = useState<Listings>({});
  useEffect(() => {
    if (
      data?.kind === "track" ||
      data?.kind === "album" ||
      data?.kind === "artist"
    ) {
      // Keep the last native snapshot for adjacent pages and their scroll positions.
      // eslint-disable-next-line react-hooks/set-state-in-effect
      setListings((previous) => ({ ...previous, [data.kind]: data }));
    }
  }, [data]);
  const [actions, setActions] = useState<ActionsTarget | null>(null);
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
    setListings({});
    try {
      await tapeMobileClient.setSelectedTags(ids);
    } catch (e) {
      setActionError(errorMessage(e));
      throw e;
    }
  }, []);
  useEffect(() => {
    if (
      app.state != null &&
      app.state.state !== "home" &&
      app.state.state !== "loading"
    )
      router.replace("/setup");
  }, [app.state, router]);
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
  const lastRange = useRef({ start: 0, end: 0 });
  useEffect(() => {
    lastRange.current = { start: 0, end: 0 };
  }, [currentGroup, snapshot?.tags]);
  const requestRange = useCallback(
    (start: number, end: number) => {
      if (!listingData) return;
      start = Math.max(0, start);
      end = Math.min(end, listingData.totalCount);
      if (start >= listingData.visibleStart && end <= listingData.visibleEnd)
        return;
      if (lastRange.current.start === start && lastRange.current.end === end)
        return;
      lastRange.current = { start, end };
      runAction(() => tapeMobileClient.setLibraryVisibleRange(start, end));
    },
    [listingData, runAction],
  );
  const closePage = useCallback(() => {
    setPage(null);
    runAction(() => tapeMobileClient.closePage());
  }, [runAction]);
  const pageRef = useRef(page);
  useEffect(() => {
    pageRef.current = page;
  }, [page]);
  useFocusEffect(
    useCallback(() => {
      const back = BackHandler.addEventListener("hardwareBackPress", () => {
        if (!pageRef.current) return false;
        closePage();
        return true;
      });
      return () => {
        back.remove();
        if (pageRef.current) closePage();
      };
    }, [closePage]),
  );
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
  const playerBar = (
    <PlayerBar
      player={player}
      onNext={() => runAction(() => tapeMobileClient.nextTrack())}
      onPrevious={() => runAction(() => tapeMobileClient.previousTrack())}
      onTogglePlayback={() =>
        runAction(() => tapeMobileClient.togglePlayback())
      }
    />
  );
  if (!snapshot)
    return (
      <View style={styles.screen}>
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
  if (page) {
    return (
      <View style={styles.screen}>
        <CatalogPage
          target={page}
          data={data}
          currentTrackId={player?.trackId ?? null}
          isPlaying={player?.status === "playing"}
          error={actionError}
          backLabel="Library"
          onBack={closePage}
          onPlay={playTrack}
          onPlayAll={(shuffle) => runAction(() => tapeMobileClient.playView(shuffle))}
        />
        {playerBar}
      </View>
    );
  }
  const tags = snapshot.tags;
  const selected = tags.hasActiveFilter
    ? tags.tags.filter((t) => t.selected)
    : [];
  const title = selected.length
    ? selected.map((t) => t.name).join(" + ")
    : "All music";
  const header = snapshot.library.header;
  const albumListing = data?.kind === "album" ? data : listings.album;
  const artistListing = data?.kind === "artist" ? data : listings.artist;
  const songListing = data?.kind === "track" ? data : listings.track;
  const shownListing =
    activeTab === "artist"
      ? artistListing
      : activeTab === "album"
        ? albumListing
        : songListing;
  const sortMenu =
    activeTab === "track" && songListing
      ? {
          options: TRACK_SORTS,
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
  const download = () =>
    setActions({
      scope: selected.length
        ? { kind: "tags", id: JSON.stringify(selected.map((t) => t.id)) }
        : { kind: "library", id: "" },
      name: title,
    });
  return (
    <View style={styles.screen}>
      <View style={styles.catalog}>
        <View style={styles.header}>
          <View style={styles.titleRow}>
            {selected.length === 1 && selected[0].imageUri && (
              <Image source={{ uri: selected[0].imageUri }} style={{ width: 96, height: 96, borderRadius: 12, marginRight: 12 }} contentFit="cover" />
            )}
            <Text numberOfLines={1} style={[styles.title, styles.titleText]}>
              {title}
            </Text>
            {selected.length > 0 && (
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
            )}
          </View>
          {selected.length === 1 && selected[0].description && (
            <Text style={{ color: colors.secondary, marginTop: 8 }}>{selected[0].description}</Text>
          )}
          <Text numberOfLines={1} style={styles.stats}>
            {plural(count, noun)}
            {activeTab !== "tags" &&
              ` · ${duration(header.durationSeconds)} · ${formatBytes(header.downloadedBytes)} on this phone`}
          </Text>
          <View style={styles.actions}>
            <Pill
              icon="play"
              label="Play"
              primary
              disabled={!playable}
              onPress={() =>
                runAction(() => tapeMobileClient.playView(false))
              }
            />
            <Pill
              icon="shuffle"
              label="Shuffle"
              disabled={!playable}
              onPress={() =>
                runAction(() => tapeMobileClient.playView(true))
              }
            />
            <View style={styles.spacer} />
            {snapshot.downloads.active && <DownloadsButton />}
            {sortMenu && (
              <SortButton
                options={sortMenu.options}
                attribute={sortMenu.attribute}
                ascending={sortMenu.ascending}
                onSort={(attribute, ascending) =>
                  runAction(() =>
                    tapeMobileClient.setLibrarySort(
                      activeTab,
                      attribute,
                      ascending,
                    ),
                  )
                }
              />
            )}
            <Pressable
              accessibilityRole="button"
              accessibilityLabel="Download"
              disabled={count === 0}
              onPress={download}
              style={({ pressed }) => [
                styles.roundButton,
                count === 0 && styles.disabled,
                pressed && styles.pressed,
              ]}
            >
              <SharedIcon name="download" size={18} color={colors.text} />
            </Pressable>
          </View>
        </View>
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
        <CatalogPager
          index={GROUPS.findIndex((group) => group.kind === activeTab)}
          onChange={swipeTab}
        >
          <TagsList
            tags={tags.tags}
            onSelect={selectTags}
            onOpenCatalog={() => {
              followCore.current = true;
              setActiveTab(currentGroup);
            }}
            onLongPress={(tag) =>
              setActions({ scope: tagScope(tag.id), name: tag.name })
            }
          />
          {songListing ? (
            <VirtualizedTrackList
              trackData={songListing}
              active={activeTab === "track"}
              currentTrackId={player?.trackId ?? null}
              onPlay={playTrack}
              onLongPress={trackActions}
              onVisibleRangeChange={(start, end) => {
                if (activeTab === "track") requestRange(start, end);
              }}
            />
          ) : (
            <CatalogLoading empty={data?.kind === "empty"} />
          )}
          {albumListing ? (
            <AlbumsList
              albums={albumListing}
              active={activeTab === "album"}
              onVisibleRangeChange={(start, end) => {
                if (activeTab === "album") requestRange(start, end);
              }}
              onOpen={openAlbum}
              onLongPress={(album) =>
                setActions({
                  scope: { kind: "album", id: album.albumId },
                  name: album.albumTitle,
                })
              }
            />
          ) : (
            <CatalogLoading empty={data?.kind === "empty"} />
          )}
          {artistListing ? (
            <ArtistsList
              artists={artistListing}
              active={activeTab === "artist"}
              onVisibleRangeChange={(start, end) => {
                if (activeTab === "artist") requestRange(start, end);
              }}
              onOpen={openArtist}
              onLongPress={(artist) =>
                setActions({
                  scope: { kind: "artist", id: artist.artistId },
                  name: artist.artistName,
                })
              }
            />
          ) : (
            <CatalogLoading empty={data?.kind === "empty"} />
          )}
        </CatalogPager>
      </View>
      {error && (
        <Text accessibilityRole="alert" style={styles.error}>
          {error}
        </Text>
      )}
      {playerBar}
      <FileActions target={actions} onClose={() => setActions(null)} />
    </View>
  );
}
function CatalogLoading({ empty }: { empty: boolean }) {
  return (
    <View style={styles.centered}>
      {empty ? (
        <Text style={styles.stats}>No music yet.</Text>
      ) : (
        <ActivityIndicator color="#F4F7F5" />
      )}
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
 * The sort button and its menu: the first attribute is checked, with its
 * direction; choosing it again reverses it. `ascending` is null when the
 * listing has no direction.
 */
function SortButton({
  options,
  attribute,
  ascending,
  onSort,
}: {
  options: { value: string; label: string }[];
  attribute: string;
  ascending: boolean | null;
  onSort: (attribute: string, ascending: boolean) => void;
}) {
  const button = useRef<ComponentRef<typeof Pressable>>(null);
  const { width } = useWindowDimensions();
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
        accessibilityLabel="Sort"
        onPress={open}
        style={({ pressed }) => [styles.roundButton, pressed && styles.pressed]}
      >
        <SharedIcon name="sort" size={18} color={colors.text} />
      </Pressable>
      <Modal transparent visible={anchor != null} onRequestClose={() => setAnchor(null)}>
        <Pressable
          accessibilityLabel="Close sort menu"
          style={StyleSheet.absoluteFill}
          onPress={() => setAnchor(null)}
        />
        {anchor && (
          <View style={[styles.menu, anchor]}>
            <Text style={styles.menuHeader}>Sort by</Text>
            {options.map((option) => {
              const active = option.value === attribute;
              return (
                <Pressable
                  key={option.value}
                  accessibilityRole="button"
                  accessibilityState={{ selected: active }}
                  onPress={() => {
                    setAnchor(null);
                    if (!active) onSort(option.value, true);
                    else if (ascending != null) onSort(option.value, !ascending);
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
                  {active && ascending != null && (
                    <Text style={styles.menuDirection}>
                      {ascending ? "↑" : "↓"}
                    </Text>
                  )}
                </Pressable>
              );
            })}
          </View>
        )}
      </Modal>
    </>
  );
}
const GUTTER = 16;
const styles = StyleSheet.create({
  screen: { flex: 1, backgroundColor: colors.background },
  catalog: { flex: 1, minHeight: 0 },
  centered: {
    flex: 1,
    alignItems: "center",
    justifyContent: "center",
    padding: 24,
  },
  text: { color: colors.text },
  header: { paddingTop: 14, paddingHorizontal: GUTTER, paddingBottom: 12 },
  titleRow: { flexDirection: "row", alignItems: "center", gap: 8 },
  titleText: { flexShrink: 1 },
  clearButton: {
    width: 30,
    height: 30,
    borderRadius: 15,
    backgroundColor: colors.raised,
    alignItems: "center",
    justifyContent: "center",
  },
  title: {
    color: colors.text,
    fontSize: 24,
    fontWeight: "700",
    letterSpacing: -0.3,
  },
  stats: { color: colors.muted, fontSize: 12, marginTop: 2 },
  actions: {
    flexDirection: "row",
    alignItems: "center",
    gap: 8,
    marginTop: 12,
  },
  spacer: { flex: 1 },
  roundButton: {
    width: 44,
    height: 44,
    borderRadius: 22,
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
  menuCheck: { width: 16 },
  menuLabel: { flex: 1, color: colors.text, fontSize: 15 },
  menuDirection: { color: colors.accent, fontSize: 16, fontWeight: "700" },
  disabled: { opacity: 0.35 },
  pressed: { opacity: 0.65 },
  tabs: {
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
