import type { AlbumSortAttributeDto, CatalogVersion, TrackSortAttributeDto } from "tape-mobile-bridge";
import { useEffect, useEffectEvent, useRef, useState, type ComponentRef, type ReactElement, type ReactNode } from "react";
import { useSharedValue } from "react-native-reanimated";
import { ActivityIndicator, Pressable, ScrollView, View } from "react-native";

import AlbumsList from "./AlbumsList";
import ArtistsList from "./ArtistsList";
import CatalogHeading from "./CatalogHeading";
import { albumSubject, artistSubject, menuAt, trackSubject, type MenuTarget } from "./CatalogMenu";
import { CollapsingCatalogTop } from "./CollapsingCatalog";
import { usePicking } from "./pick";
import PlayBar from "./PlayBar";
import { Item, PopupMenu, Separator, usePopupMenuStyles, type PopupAnchor } from "./PopupMenu";
import type { ScrollMemory } from "./scrollMemory";
import SharedIcon, { type SharedIconName } from "./SharedIcon";
import { Text } from "./Text";
import { makeStyles, useColors } from "./theme";
import VirtualizedTrackList from "./VirtualizedTrackList";

import type { CatalogPageTarget, Group } from "@/src/navigation/routes";
import { retryCatalog, useCatalogFailure } from "@/src/navigation/store";
import { tapeMobileClient } from "@/src/tape/client";
import { formatBytes } from "@/src/tape/downloads";
import { plural } from "@/src/tape/format";
import type { LibraryDataDto, LibraryViewDto, TagDto, TrackRowDto } from "@/src/tape/types";

/** The Library's listings: its rows, and the groups the Add music sheet browses. */
export const GROUPS = [
  { kind: "track", label: "Tracks", icon: "playing" },
  { kind: "album", label: "Albums", icon: "library" },
  { kind: "artist", label: "Artists", icon: "person" },
] as const satisfies readonly { kind: Group; label: string; icon: SharedIconName }[];
export type { Group };
export type ListingData = Extract<LibraryDataDto, { kind: Group }>;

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

/**
 * A listing of the Library (its tracks, albums or artists; a tag's tracks)
 * under its heading, which scrolls away with it. `heading` replaces the
 * heading and its Play bar (a tag being edited); in the Add music sheet
 * there is no Play bar.
 */
export default function LibraryListing({
  listing, catalogVersion, scrollKey, localOnly, header, tag, scrollMemory, covered, currentTrackId,
  onPlay, runAction, onOpen, onMenu, heading, footer, scrollToTop,
}: {
  listing: ListingData;
  catalogVersion: CatalogVersion;
  scrollKey: string;
  localOnly: boolean;
  header: LibraryViewDto["header"];
  tag?: TagDto;
  scrollMemory: ScrollMemory;
  covered: boolean;
  currentTrackId: string | null;
  onPlay: (track: TrackRowDto) => void;
  runAction: (action: () => Promise<void>) => void;
  onOpen: (page: CatalogPageTarget) => void;
  /** A track's or an album's menu. */
  onMenu?: (menu: MenuTarget) => void;
  heading?: ReactNode;
  /** Under a list of tracks. */
  footer?: ReactElement | null;
  /** A new value scrolls a list of tracks to its top. */
  scrollToTop?: number;
}) {
  const styles = useStyles();
  const picking = usePicking() != null;
  const [height, setHeight] = useState(100);
  const offset = useSharedValue(0);
  const lastRange = useRef<string | null>(null);
  // What the list shows, for the core's window to follow again once uncovered.
  const visible = useRef<{ start: number; end: number } | null>(null);
  const requestRange = (start: number, end: number) => {
    visible.current = { start, end };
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
  // The catalog served another view while this listing was covered: its
  // window is not the one on screen. Ask for the rows shown, at the version
  // of the rows shown.
  const resend = useEffectEvent(() => {
    if (visible.current != null) requestRange(visible.current.start, visible.current.end);
  });
  useEffect(() => {
    if (!covered) resend();
  }, [covered]);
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
          onPlay={onPlay} onLongPress={(track, event) => onMenu?.(menuAt(trackSubject(track), event))} footer={footer} scrollToTop={scrollToTop} />
      ) : listing.kind === "album" ? (
        <AlbumsList {...common} albums={listing}
          onOpen={(album) => onOpen({ kind: "album", id: album.albumId, title: album.albumTitle })}
          onLongPress={(album, event) => onMenu?.(menuAt(albumSubject(album.albumId, album.albumTitle, album.artistName, album.artworkPath), event))} />
      ) : (
        <ArtistsList {...common} artists={listing}
          onOpen={(artist) => onOpen({ kind: "artist", id: artist.artistId, title: artist.artistName })}
          onLongPress={(artist, event) => onMenu?.(menuAt(artistSubject(artist.artistId, artist.artistName, artist.albumCount), event))} />
      )}
      <CollapsingCatalogTop offset={offset} height={height} onHeight={setHeight}>
        {heading ?? (
          <CatalogHeading
            // A tag's summary below tells what is on this phone.
            facts={`${plural(listing.totalCount, listing.kind)} · ${duration(header.durationSeconds)}${tag ? "" : ` · ${formatBytes(header.downloadedBytes)} on this phone`}`}
            tag={tag ?? null}
          >
            {picking ? null : (
              <PlayBar disabled={header.downloadedBytes === 0}
                onPlay={() => runAction(() => tapeMobileClient.playView(catalogVersion, false))}
                onShuffle={() => runAction(() => tapeMobileClient.playView(catalogVersion, true))} />
            )}
          </CatalogHeading>
        )}
      </CollapsingCatalogTop>
    </View>
  );
}

/**
 * A page waiting for the catalog. A page waits only while the catalog is
 * driven to it: a failed command is this page's, shown with Try again.
 */
export function CatalogLoading() {
  const colors = useColors();
  const styles = useStyles();
  const failure = useCatalogFailure();
  return (
    <View style={styles.centered}>
      {failure != null ? (
        <>
          <Text accessibilityRole="alert" style={styles.failure}>{failure.message}</Text>
          <Pressable accessibilityRole="button" onPress={retryCatalog} style={styles.retry}>
            <Text style={styles.retryLabel}>Try again</Text>
          </Pressable>
        </>
      ) : (
        <ActivityIndicator accessibilityLabel="Loading" color={colors.text} />
      )}
    </View>
  );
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
  disabled = false,
}: {
  disabled?: boolean;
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
        accessibilityState={{ selected: localOnly, disabled }}
        disabled={disabled}
        onPress={open}
        style={({ pressed }) => [styles.roundButton, (pressed || disabled) && styles.pressed]}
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

/** A listing as the catalog last showed it, kept on screen under a page opened over it. */
export type KeptListing = { key: string; data: ListingData; view: LibraryViewDto; scrollKey: string };

/**
 * The listing `key` names: the catalog's while it shows it (`listing`), then
 * as it last was while `keep` (a page over it, another tab using the
 * catalog). `live`: the catalog shows it now.
 */
export function useKeptListing(
  key: string | undefined,
  listing: ListingData | null,
  view: LibraryViewDto | undefined,
  keep: boolean,
): { kept: KeptListing | null; live: boolean } {
  const [last, setLast] = useState<KeptListing | null>(null);
  const scrollKey = view?.scrollKey;
  const live = key != null && listing != null && view != null && scrollKey != null;
  const kept = last?.key === key && (live || keep) ? last : null;
  if (live && (last?.view !== view || last.key !== key)) {
    setLast({ key, data: listing, view, scrollKey });
  } else if (!live && kept == null && last != null) {
    setLast(null);
  }
  return { kept, live };
}

/** The sort and filter button of `listing` (a tag's tracks have its own order too). */
export function ListingSortButton({
  listing,
  catalogVersion,
  localOnly,
  tagged,
  disabled,
  runAction,
}: {
  listing: ListingData;
  catalogVersion: CatalogVersion;
  localOnly: boolean;
  tagged: boolean;
  /** The listing is not the catalog's now: its sort and filter would not reach it. */
  disabled?: boolean;
  runAction: (action: () => Promise<void>) => void;
}) {
  return (
    <SortFilterButton
      disabled={disabled}
      sort={listing.kind === "track" ? {
        options: bindSort(trackSortOptions(listing.sort, tagged),
          (attribute, ascending) => runAction(() => tapeMobileClient.dispatchLibrary({ kind: "sortTracks", version: catalogVersion, attribute, ascending }))),
        keys: listing.sort,
      } : listing.kind === "album" ? {
        options: bindSort(ALBUM_SORTS, (attribute, ascending) =>
          runAction(() => tapeMobileClient.dispatchLibrary({ kind: "sortAlbums", version: catalogVersion, attribute, ascending }))),
        keys: listing.sort,
      } : null}
      localOnly={localOnly}
      onLocalOnly={(next) => runAction(() => tapeMobileClient.dispatchLibrary({ kind: "setLocalOnly", localOnly: next }))}
    />
  );
}

const useStyles = makeStyles((colors) => ({
  // It clips: the heading and the Play bar scroll up out of it, under the header.
  catalog: { flex: 1, minHeight: 0, overflow: "hidden" },
  centered: {
    flex: 1,
    alignItems: "center",
    justifyContent: "center",
    padding: 24,
  },
  failure: { color: colors.error, fontSize: 13, textAlign: "center" },
  retry: { marginTop: 12, paddingHorizontal: 16, paddingVertical: 10 },
  retryLabel: { color: colors.muted },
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
}));
