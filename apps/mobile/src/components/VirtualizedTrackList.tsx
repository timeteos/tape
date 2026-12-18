import { onRemoteLabel, reported, targetFiles, useRemoteName, useTargetFiles } from "@/src/tape/useTarget";
import React, {
  createContext,
  useCallback,
  useContext,
  useMemo,
  useState,
} from "react";
import { Platform, Pressable, StyleSheet, View } from "react-native";
import { Image } from "expo-image";
import { Text } from "./Text";
import { TrackSwipe } from "./SwipeRow";
import SharedIcon from "./SharedIcon";
import type { SharedValue } from "react-native-reanimated";
import type { ScrollMemory } from "./scrollMemory";
import type { MenuPress } from "./CatalogMenu";
import TrackPages, { type TrackTouch } from "./TrackPages";
import CatalogViewport from "./CatalogViewport";
import { railPadding, RAIL_WIDTH } from "./Rail";
import { act, fileLabel, fileMark, OffIcon, RemoteMark, TrackFileIcon, useCompleting } from "@/src/components/Downloads";
import { pressFile } from "@/src/tape/downloads";
import { artworkUri, sameArtwork } from "@/src/tape/artwork";
import { currentApp, useRailSide } from "@/src/tape/useAppSnapshot";
import type { RailRowDto, RailSideDto, TrackDataDto, TrackRowDto } from "@/src/tape/types";
import { fonts, makeStyles, useColors } from "./theme";
import { pickRowAccessibility, PickSlot, usePicking, type PickItem } from "./pick";
import { RemoveButton, useRemoval } from "./TagEdit";

const TRACK_ROW_HEIGHT = 64;

/** A row's cover, in dp (as the native page draws it: `TrackPage.kt`). */
const ARTWORK_SIZE = 44;

function pressTrack(track: TrackRowDto, onPlay: (track: TrackRowDto) => void) {
  const app = currentApp();
  if (app?.remote.device && !app.remote.connected) return;
  const available = reported(targetFiles(app), track.blob);
  if (available ?? track.file === "local") onPlay(track);
  else if (available == null) act(() => pressFile(track));
}

type VirtualizedTrackListProps = {
  trackData: TrackDataDto;
  /** Whether only what is on this phone is listed: it changes the empty text, and the core starts the listing anew. */
  localOnly: boolean;
  currentTrackId: string | null;
  onPlay: (track: TrackRowDto) => void;
  /** A long press: the track's menu opens where it was. */
  onLongPress: (track: TrackRowDto, event: MenuPress) => void;
  /** Under the rows: what an edited tag adds. */
  footer?: React.ReactElement | null;
  /** A new value scrolls the list to its top: a tag's edit starts with its fields in sight. */
  scrollToTop?: number;
  onVisibleRangeChange: (start: number, end: number) => void;
  /** The listing shown, and the offsets kept for the ones seen. */
  scrollKey: string;
  scrollMemory: ScrollMemory;
  /** What the top of the Library covers: the list starts under it. */
  topInset: number;
  /** Receives the list's scroll offset. */
  scrollY: SharedValue<number>;
};

// --- Track list context: the rows' actions (stable callbacks) ---
type TrackListContextValue = {
  onPlay: (track: TrackRowDto) => void;
  onLongPress: (track: TrackRowDto, event: MenuPress) => void;
};

const TrackListContext = createContext<TrackListContextValue | null>(null);

// --- PlaceholderRow ---
const PlaceholderRow = React.memo<{ index: number }>(({ index }) => {
  const styles = useStyles();
  return (
    <View style={[styles.trackRow, styles.placeholderRow]}>
      <View style={styles.artwork} />
      <View style={styles.trackInfo}>
        <View style={[styles.skeleton, { width: `${45 + ((index * 37) % 35)}%` }]} />
        <View style={[styles.skeleton, styles.skeletonShort]} />
      </View>
    </View>
  );
});
PlaceholderRow.displayName = "PlaceholderRow";

// --- ScrubTrackRow: what a rail drag shows, its props changing in place ---
const ScrubTrackRow = React.memo<{ track: RailRowDto | undefined; index: number; railSide: RailSideDto; live?: TrackRowDto }>(
  ({ track, index, railSide, live }) => {
    const styles = useStyles();
    const available = reported(useTargetFiles(), track?.blob);
    if (track === undefined) return <PlaceholderRow index={index} />;
    const uri = artworkUri(track.artwork, ARTWORK_SIZE);
    const status = <View style={styles.fileIcon}>{live ? <TrackFileIcon track={live} />
      : available != null ? available ? <RemoteMark /> : <OffIcon />
      : <Text style={styles.trackSubtitle}>{track.file && fileMark[track.file]}</Text>}</View>;
    return (
      <View style={[styles.trackRow, railPadding[railSide]]}>
        {railSide === "right" && status}
        <View style={styles.rowBody}>
          <View style={styles.artwork}>
            <Image
              source={uri ? { uri } : null}
              cachePolicy="memory-disk"
              recyclingKey={uri ?? undefined}
              transition={0}
              style={styles.artworkImage}
            />
          </View>
          <View style={styles.trackInfo}>
            <Text style={[styles.trackTitle, !(available ?? track.file === "local") && styles.remoteText]} numberOfLines={1}>
              {track.title || "Unknown Title"}
            </Text>
            <Text style={styles.trackSubtitle} numberOfLines={1}>
              {track.subtitle || "Unknown Artist"}
            </Text>
          </View>
          <Text style={styles.trackDuration}>{track.detail}</Text>
        </View>
        {railSide === "left" && status}
      </View>
    );
  },
);
ScrubTrackRow.displayName = "ScrubTrackRow";

// --- MemoizedTrackRow ---
const MemoizedTrackRow = React.memo<{ track: TrackRowDto; current: boolean; railSide: RailSideDto }>(
  ({ track, current, railSide }) => {
    const styles = useStyles();
    const colors = useColors();
    const ctx = useContext(TrackListContext)!;
    const picking = usePicking();
    const removal = useRemoval();
    const nativePage = Platform.OS === "android" && picking == null && removal == null;
    const [displayedCover, setDisplayedCover] = useState<string | null>(null);
    const uri = artworkUri(track.artwork, ARTWORK_SIZE);
    const coverReady = nativePage && uri != null ? () => setDisplayedCover(uri) : undefined;
    const removed = removal?.removed.has(track.id) ?? false;
    const available = reported(useTargetFiles(), track.blob);
    const remoteName = useRemoteName();
    const local = available ?? track.file === "local";
    const pick = trackPick(track);
    const pickA11y = picking != null ? pickRowAccessibility(picking.picks, pick) : null;
    const completing = useCompleting(track);
    // Picking, the slot marks the track; editing a tag, it shows the file.
    const fileSlot = picking != null ? <PickSlot item={pick} /> : (
      <View style={styles.fileIcon}>
        <TrackFileIcon track={track} completing={completing} />
      </View>
    );

    const row = (
      <TrackSwipe trackId={track.id} enabled={picking == null && removal == null && local}>
      <Pressable
        style={[styles.trackRow, railPadding[railSide], current && styles.trackRowCurrent]}
        // Only a local player treats a tap on an unavailable row as a file action.
        // Picking, a tap marks it; editing a tag, it does nothing.
        {...pickA11y}
        accessibilityLabel={pickA11y != null ? pickA11y.accessibilityLabel
          : removal != null ? (removed ? `Keep ${track.title} in the tag` : `Remove ${track.title} from the tag`)
          : `${track.title}. ${available != null ? (available ? `${onRemoteLabel(remoteName)}. Play` : `Not on ${remoteName ?? "the remote player"}`) : local ? "Play" : fileLabel(track)}`}
        onPress={() => picking != null ? picking.toggle(pick)
          : removal != null ? removal.toggle(track.id)
          : pressTrack(track, ctx.onPlay)}
        onLongPress={picking != null || removal != null ? undefined : (event) => ctx.onLongPress(track, event)}
      >
        {railSide === "right" && fileSlot}
        {removal != null ? (
          <View style={styles.removeSlot}>
            <RemoveButton
              label={removed ? `Keep ${track.title}` : `Remove ${track.title} from the tag`}
              removed={removed}
              onPress={() => removal.toggle(track.id)}
            />
          </View>
        ) : null}
        <View style={[styles.rowBody, removed && styles.removed]}>
        <View style={styles.artwork}>
          {/* As the rail's rows show it: no fade, so a cover they loaded shows at once. */}
          <Image
            source={uri ? { uri } : null}
            onDisplay={coverReady}
            onError={coverReady}
            cachePolicy="memory-disk"
            recyclingKey={uri ?? undefined}
            transition={0}
            style={styles.artworkImage}
          />
          {current ? (
            <View style={styles.artworkOverlay}>
              <SharedIcon name="pause" size={16} color={colors.accent} />
            </View>
          ) : null}
        </View>

        <View style={styles.trackInfo}>
          <Text
            style={[
              styles.trackTitle,
              !local && styles.remoteText,
              current && styles.currentText,
            ]}
            numberOfLines={1}
          >
            {track.title ?? "Unknown Title"}
          </Text>
          <Text style={styles.trackSubtitle} numberOfLines={1}>
            {[track.artist, track.album].filter(Boolean).join(" · ") ||
              "Unknown Artist"}
          </Text>
        </View>

        <Text style={styles.trackDuration}>{track.durationLabel}</Text>
        </View>
        {railSide === "left" && fileSlot}
      </Pressable>
      </TrackSwipe>
    );
    if (!nativePage) return row;
    // Keep the native page visible while the interactive row decodes its cover.
    return <View style={[styles.rowBacking, uri !== null && displayedCover !== uri && styles.awaitingCover]}>{row}</View>;

  },
  (prev, next) =>
    prev.current === next.current &&
    prev.railSide === next.railSide &&
    prev.track.id === next.track.id &&
    prev.track.title === next.track.title &&
    prev.track.artist === next.track.artist &&
    prev.track.album === next.track.album &&
    prev.track.albumId === next.track.albumId &&
    prev.track.artists.map((artist) => artist.id).join() === next.track.artists.map((artist) => artist.id).join() &&
    sameArtwork(prev.track.artwork, next.track.artwork) &&
    prev.track.durationLabel === next.track.durationLabel &&
    prev.track.blob === next.track.blob &&
    prev.track.file === next.track.file &&
    prev.track.failure === next.track.failure &&
    prev.track.reportedOn.join() === next.track.reportedOn.join(),
);
MemoizedTrackRow.displayName = "MemoizedTrackRow";

/** A track as the Add music sheet marks it. */
export function trackPick(track: TrackRowDto): PickItem {
  return {
    kind: "track",
    id: track.id,
    title: track.title,
    subtitle: [track.artist, track.album].filter(Boolean).join(" · "),
    artwork: track.artwork,
    albumId: track.albumId,
    artistIds: track.artists.map((artist) => artist.id),
  };
}

// --- VirtualizedTrackList ---
function VirtualizedTrackList({
  trackData,
  localOnly,
  currentTrackId,
  onPlay,
  onLongPress,
  footer,
  scrollToTop,
  onVisibleRangeChange,
  scrollKey,
  scrollMemory,
  topInset,
  scrollY,
}: VirtualizedTrackListProps) {
  const styles = useStyles();
  const railSide = useRailSide();
  const picking = usePicking();
  const removal = useRemoval();
  const showTrackPages = Platform.OS === "android" && picking == null && removal == null;
  const handleTrackTouch = useCallback(({ nativeEvent }: TrackTouch) => {
    const track = trackData.rows.find(row => row.id === nativeEvent.id);
    if (!track) return;
    if (nativeEvent.longPress) onLongPress(track, { nativeEvent });
    else pressTrack(track, onPlay);
  }, [trackData.rows, onLongPress, onPlay]);
  const contextValue = useMemo(() => ({ onPlay, onLongPress }), [onPlay, onLongPress]);
  const renderRow = useCallback((track: TrackRowDto | undefined, index: number) => (
    track === undefined ? <PlaceholderRow index={index} /> :
      <MemoizedTrackRow track={track} current={track.id === currentTrackId} railSide={railSide} />
  ), [currentTrackId, railSide]);
  const renderScrubRow = useCallback((track: RailRowDto | undefined, index: number) => (
    <ScrubTrackRow track={track} index={index} railSide={railSide} />
  ), [railSide]);

  const renderSettledScrubRow = useCallback((track: RailRowDto | undefined, index: number) => (
    <ScrubTrackRow track={track} index={index} railSide={railSide} live={trackData.rows[index - trackData.visibleStart]} />
  ), [railSide, trackData.rows, trackData.visibleStart]);

  return (
    <TrackListContext.Provider value={contextValue}>
      <CatalogViewport
        key={scrollKey}
        total={trackData.totalCount}
        window={trackData}
        rail={trackData.rail}
        renderRow={renderRow}
        backdrop={showTrackPages ? (
          <TrackPages statusOnLeft={railSide === "right"} data={trackData} rowHeight={TRACK_ROW_HEIGHT} currentId={currentTrackId} onTrackTouch={handleTrackTouch} />
        ) : undefined}
        renderScrubRow={renderScrubRow}
        renderSettledScrubRow={renderSettledScrubRow}
        rowHeight={TRACK_ROW_HEIGHT}
        scrollKey={scrollKey}
        scrollMemory={scrollMemory}
        scrollY={scrollY}
        topInset={topInset}
        scrollToTop={scrollToTop}
        onVisibleRangeChange={onVisibleRangeChange}
        footer={footer}
        empty={<Text style={styles.empty}>
          {localOnly ? "Nothing on this phone yet." : "No songs match this selection."}
        </Text>}
      />
    </TrackListContext.Provider>
  );
}

const useStyles = makeStyles((colors) => ({
  trackRow: {
    flexDirection: "row",
    alignItems: "center",
    height: TRACK_ROW_HEIGHT,
  },
  placeholderRow: { paddingHorizontal: RAIL_WIDTH },
  rowBacking: { backgroundColor: colors.background },
  awaitingCover: { opacity: 0 },
  trackRowCurrent: { backgroundColor: colors.accentTint },
  artwork: {
    width: ARTWORK_SIZE,
    height: ARTWORK_SIZE,
    borderRadius: 6,
    overflow: "hidden",
    backgroundColor: colors.surface,
  },
  artworkImage: { width: "100%", height: "100%" },
  artworkOverlay: {
    ...StyleSheet.absoluteFill,
    justifyContent: "center",
    alignItems: "center",
    backgroundColor: "rgba(0, 0, 0, 0.55)",
  },
  rowBody: { alignItems: "center", flex: 1, flexDirection: "row", minWidth: 0 },
  removed: { opacity: 0.35 },
  removeSlot: { alignItems: "center", marginRight: 12 },
  trackInfo: { flex: 1, minWidth: 0, marginLeft: 12, justifyContent: "center" },
  trackTitle: { color: colors.text, fontSize: 15, fontWeight: "500" },
  currentText: { color: colors.accent },
  trackSubtitle: { color: colors.muted, fontSize: 12, marginTop: 2 },
  trackDuration: {
    marginLeft: 12,
    color: colors.muted,
    fontSize: 12,
    fontFamily: fonts.mono,
    fontVariant: ["tabular-nums"],
  },
  remoteText: { color: colors.muted },
  fileIcon: { width: RAIL_WIDTH, alignItems: "center" },
  skeleton: {
    height: 10,
    borderRadius: 5,
    backgroundColor: colors.surface,
  },
  empty: { color: colors.secondary, paddingVertical: 24, textAlign: "center" },
  skeletonShort: { width: "30%", marginTop: 8 },
}));

export default VirtualizedTrackList;
