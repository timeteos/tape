import React, { useCallback, useEffect, useMemo, useRef, useState, type ComponentRef } from "react";
import { Image as NativeImage, Platform, useWindowDimensions, View } from "react-native";
import { Text } from "./Text";
import { Image } from "expo-image";
import { GestureDetector } from "react-native-gesture-handler";
import Animated, {
  Easing,
  interpolate,
  interpolateColor,
  useAnimatedStyle,
  useDerivedValue,
  useFrameCallback,
  useSharedValue,
  type FrameCallback,
  type FrameInfo,
  type SharedValue,
} from "react-native-reanimated";
import { useSafeAreaInsets } from "react-native-safe-area-context";
import { scheduleOnRN } from "react-native-worklets";

import type { RepeatDto, TracklistVersion } from "tape-mobile-bridge";
import { act } from "@/src/components/Downloads";
import type { OpenPage } from "@/src/navigation/routes";
import { tapeMobileClient } from "@/src/tape/client";
import { artworkUri } from "@/src/tape/artwork";
import type { ArtworkDto } from "@/src/tape/types";
import { useApp } from "@/src/tape/useAppSnapshot";
import PlayerBar, { PLAYER_BAR_ARTWORK_SIZE, type PlayerBarFrame } from "./PlayerBar";
import MarqueeText from "./MarqueeText";
import PlayerClose, { PLAYER_TOP_HEIGHT } from "./PlayerClose";
import SeekBar, { COMPACT_SEEK_HEIGHT, COMPACT_SEEK_INSET, SEEK_HEIGHT, SEEK_INSET } from "./SeekBar";
import SharedIcon from "./SharedIcon";
import Transport, { COMPACT_TRANSPORT_HEIGHT, TRANSPORT_HEIGHT } from "./Transport";
import { entryAt, ROW_ARTWORK_SIZE } from "./Tracklist";
import { usePlayerSwipes, type SwipeDirection } from "./usePlayerSwipes";
import { makeStyles, useColors } from "./theme";

/**
 * The title's line and the artist and album's: one each, whatever the
 * track (a long title is cut, and goes by when tapped), so that nothing
 * under the cover ever moves.
 */
const TITLE_LINE = 28;
const BYLINE_LINE = 22;
const TITLES_GAP = 4;
const TITLES_HEIGHT = TITLE_LINE + TITLES_GAP + BYLINE_LINE;
/**
 * What is seen between the cover and the title, and between the artist and
 * album and the seek bar's thumb: the text in the middle.
 */
const TEXT_ROOM = 24;
const MIN_PAD_TOP = 12;
const MIN_GAP = 4;
/** The fixed heights under the cover, excluding the adaptive padding around titles. */
const LOWER_CONTENT = TITLES_HEIGHT + SEEK_HEIGHT + TRANSPORT_HEIGHT;
/** How long the swiped-in cover stays when the core's update does not come. */
const HOLD_MS = 2000;
/** How long the page takes to grow out of the player above the tab bar, or back into it. */
const GROW_MS = 280;
const GROW_EASING = Easing.out(Easing.cubic);
/**
 * The most a frame moves the growth on: one frame's worth at 60 Hz. A frame
 * that comes late (the page's first drawing, a decode) holds the growth
 * where it is instead of making it jump ahead.
 */
const GROW_STEP_MS = 1000 / 60;
/**
 * Dragged down this far, the page has lost the room over its cover (the
 * status bar's and the down button's): dragged, it starts at its cover.
 */
const TOP_FADE = 80;
/** The corners of the artwork in the player above the tab bar. */
const BAR_ARTWORK_RADIUS = 4;

/**
 * The track a swipe went to, until the core says both the tracklist head and
 * player track have landed on it: its cover stays untouched until then.
 */
type Held = {
  fromHead: number | null;
  fromTrackId: string | null;
  fromVersion: TracklistVersion;
  targetPosition: number;
  targetTrackId: string | null;
  slot: Slot;
};

/**
 * The Now playing page: the cover across the screen, the track's title, its
 * artist and album, the seek bar, and one row of buttons: tags, previous,
 * play or pause, next, tracklist. The artist and album open their pages; the
 * down button and a swipe down close the page.
 *
 * Opened from the player above the tab bar, the page grows out of it: its
 * top rises from the bar's, which fades out over it, and the cover flies
 * from the bar's artwork to its place. The down button shrinks it back.
 * Opened otherwise, it rises from the bottom.
 */
export default function NowPlaying({
  from: frame,
  closeRef,
  onClose,
  onLanded,
  onCompact,
  onOpenTracklist,
  onOpenPage,
}: {
  /** The player above the tab bar that opened the page, if one did. */
  from: PlayerBarFrame | null;
  /** Set to the page's own close, which shrinks it back: for the back button. */
  closeRef: React.RefObject<(() => void) | null>;
  /** The page has shrunk back: the screen can go. */
  onClose: () => void;
  /** The page has grown to its place: what waited for it can come. */
  onLanded: () => void;
  /** Whether the screen uses compact controls so Tracklist matches Transport height. */
  onCompact?: (compact: boolean) => void;
  onOpenTracklist: () => void;
  onOpenPage: OpenPage;
}) {
  const styles = useStyles();
  const colors = useColors();
  const app = useApp();
  const player = app?.player ?? null;
  const tracklist = app?.tracklist ?? null;
  const { width, height: windowHeight } = useWindowDimensions();
  const insets = useSafeAreaInsets();
  // On iOS the modal is presented over the root layout, whose padding keeps
  // the other screens off the top and sides: the page takes those insets
  // itself. On Android it is drawn inside that padding.
  const edges = Platform.OS === "ios" ? insets : { ...insets, top: 0, left: 0, right: 0 };
  const [pageHeight, setPageHeight] = useState<number | null>(null);
  const [held, setHeld] = useState<Held | null>(null);
  // Cumulative virtual page index for the 3-slot cover ring: incremented or
  // decremented on each swipe so the swiped-in cover never shifts or resets.
  const [pageIndex, setPageIndex] = useState(0);
  const hasTrack = player != null && player.trackId != null;
  const trackId = player?.trackId ?? null;
  // The Tracklist sets it; the swipe to the next cover follows it.
  const repeat: RepeatDto = tracklist?.repeat ?? "off";

  // The tracklist's page follows the current track: its neighbours' covers come with it.
  const tracklistVersion = tracklist?.version ?? null;
  useEffect(() => {
    act(() => tapeMobileClient.readTracklistPage(null));
  }, []);

  const head = tracklist?.head ?? null;
  // Wait for both `tracklist.head` and `player.trackId` to reach the swiped
  // target before clearing `held`, so split updates never remount or revert the cover.
  const heldLanded =
    held != null &&
    head === held.targetPosition &&
    (held.targetPosition !== held.fromHead || tracklistVersion !== held.fromVersion) &&
    (held.targetTrackId != null
      ? trackId === held.targetTrackId
      : held.fromTrackId == null || trackId !== held.fromTrackId);
  if (heldLanded) setHeld(null);
  useEffect(() => {
    if (held == null) return;
    const timer = setTimeout(() => setHeld(null), HOLD_MS);
    return () => clearTimeout(timer);
  }, [held]);

  // Where a swipe goes: the entry before the current one, and the one after it
  // (wrapping to 0 at the end when Repeat All is active).
  const previousPosition: number | null = head != null && head > 0 ? head - 1 : null;
  const nextPosition: number | null =
    tracklist == null || tracklist.totalCount === 0
      ? null
      : head == null
        ? 0
        : head + 1 < tracklist.totalCount
          ? head + 1
          : repeat === "all"
            ? 0
            : null;
  const onSwipe = (direction: SwipeDirection) => {
    const target = direction === "next" ? nextPosition : previousPosition;
    if (target == null || tracklistVersion == null) {
      // The tracklist changed under the finger: the covers go back.
      snapBack();
      return;
    }
    const nextPage = pageIndex + (direction === "next" ? 1 : -1);
    setPageIndex(nextPage);
    restX.set(-nextPage * width);
    const slot = direction === "next" ? nextSlot : previousSlot;
    const entry = tracklist != null ? entryAt(tracklist, target) : null;
    if (slot != null) {
      setHeld({
        fromHead: head,
        fromTrackId: trackId,
        fromVersion: tracklistVersion,
        targetPosition: target,
        targetTrackId: entry?.id ?? null,
        slot,
      });
    }
    const sameEntry = target === head;
    // A swipe picks the track beside without restarting (unlike Previous past
    // the first seconds) and preserves paused state when music is paused.
    act(async () => {
      try {
        await tapeMobileClient.activateTracklistEntry(tracklistVersion, target, false);
        if (sameEntry) setHeld(null);
      } catch (error) {
        setHeld(null);
        throw error;
      }
    });
  };

  // The page grows (`grow` from 0 to 1) once its size and place are known;
  // until then it is not drawn.
  const [origin, setOrigin] = useState<{ x: number; y: number } | null>(null);
  const screen = useRef<ComponentRef<typeof View>>(null);
  const grow = useSharedValue(0);
  const ready = useSharedValue(0);
  // The full covers come once the page has landed: decoding them as it
  // starts to grow would hold the frames it grows on. Until then the cover
  // that flies is the bar's artwork, which is already decoded.
  const [landed, setLanded] = useState(false);
  // Set once the full cover is on screen, under the one that flew.
  const covered = useSharedValue(0);
  const showCovered = () => covered.set(1);
  const noArtwork = player?.artwork == null;
  useEffect(() => {
    if (landed && noArtwork) covered.set(1);
  }, [landed, noArtwork, covered]);
  // The growth runs on the frames drawn, not on the clock (see `GROW_STEP_MS`):
  // from `growFrom` to `growTo`, `growPhase` its time, 0 to 1.
  const growFrom = useSharedValue(0);
  const growTo = useSharedValue(0);
  const growPhase = useSharedValue(1);
  const onCloseRef = useRef(onClose);
  const onLandedRef = useRef(onLanded);
  useEffect(() => {
    onCloseRef.current = onClose;
    onLandedRef.current = onLanded;
  });
  // The frame callback, once made: it runs only while the page grows or shrinks.
  const growthRef = useRef<FrameCallback | null>(null);
  // Which move is the last one: the end of one a close replaced does nothing.
  const growMove = useRef(0);
  const growId = useSharedValue(0);
  const growDone = useCallback((to: number, move: number) => {
    if (move !== growMove.current) return;
    growthRef.current?.setActive(false);
    if (to === 1) {
      setLanded(true);
      onLandedRef.current();
    } else onCloseRef.current();
  }, []);
  const growFrame = useCallback(
    (frame: FrameInfo) => {
      "worklet";
      if (growPhase.get() >= 1) return;
      const step = Math.min(frame.timeSincePreviousFrame ?? 0, GROW_STEP_MS);
      const phase = Math.min(1, growPhase.get() + step / GROW_MS);
      growPhase.set(phase);
      const from = growFrom.get();
      grow.set(from + (growTo.get() - from) * GROW_EASING(phase));
      if (phase >= 1) scheduleOnRN(growDone, growTo.get(), growId.get());
    },
    [growPhase, growFrom, growTo, grow, growId, growDone],
  );
  const growth = useFrameCallback(growFrame, false);
  useEffect(() => {
    growthRef.current = growth;
  }, [growth]);
  const growTowards = (to: number) => {
    growMove.current += 1;
    growId.set(growMove.current);
    growFrom.set(grow.get());
    growTo.set(to);
    growPhase.set(0);
    growth.setActive(true);
  };
  // Touches wait for the page to land, and stop once it starts to close.
  const [closing, setClosing] = useState(false);
  // Set at once, for a second close before the first has rendered.
  const closeStarted = useRef(false);
  const interactive = landed && !closing;
  const measured = pageHeight != null && origin != null;
  // The frame the growth waits for, until it starts.
  const opening = useRef<number | null>(null);
  useEffect(() => {
    // Closed before it was measured, the page never grows.
    if (!measured || closeStarted.current) return;
    // Two frames after the page is mounted, once it is drawn: started any
    // sooner, the growth would be half done by its first frame.
    opening.current = requestAnimationFrame(() => {
      opening.current = requestAnimationFrame(() => {
        opening.current = null;
        ready.set(1);
        growTowards(1);
      });
    });
    return () => {
      if (opening.current != null) cancelAnimationFrame(opening.current);
    };
    // Once, when the page has its size and place.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [measured]);
  // The page shrinks back from where it is: grown, or dragged down by a
  // swipe, which it keeps (see `pageStyle`), and its top with it.
  const dragY = useSharedValue(0);
  const shrinkAndClose = () => {
    if (closeStarted.current) return;
    closeStarted.current = true;
    setClosing(true);
    // Closed before it started to grow, the page was never drawn: it just goes.
    if (ready.get() === 0) {
      if (opening.current != null) cancelAnimationFrame(opening.current);
      opening.current = null;
      onClose();
      return;
    }
    growTowards(0);
  };
  useEffect(() => {
    closeRef.current = shrinkAndClose;
  });

  const { gesture, scrollX, restX, snapBack } = usePlayerSwipes({
    pageWidth: width,
    pageIndex,
    dragY,
    hasPrevious: previousPosition != null && held == null,
    hasNext: nextPosition != null && held == null,
    enabled: held == null,
    onSwipe,
    onClose: shrinkAndClose,
  });

  // The cover is always square so square artwork is never cropped. It spans
  // edge-to-edge whenever the screen fits the lower controls (first tightening
  // the vertical room around the titles, then switching SeekBar and Transport
  // to compact height on 16:9 phones); only on even shorter screens does the
  // square shrink and center horizontally.
  const available = (pageHeight ?? Infinity) - edges.top - edges.bottom - PLAYER_TOP_HEIGHT;
  const compact = available - width < LOWER_CONTENT + MIN_PAD_TOP + MIN_GAP;
  useEffect(() => {
    onCompact?.(compact);
  }, [compact, onCompact]);
  const seekHeight = compact ? COMPACT_SEEK_HEIGHT : SEEK_HEIGHT;
  const seekInset = compact ? COMPACT_SEEK_INSET : SEEK_INSET;
  const transportHeight = compact ? COMPACT_TRANSPORT_HEIGHT : TRANSPORT_HEIGHT;
  const lowerContent = TITLES_HEIGHT + seekHeight + transportHeight;
  const extraForTitles = available - width - lowerContent;
  const lowerGap = Math.max(MIN_GAP, Math.min(TEXT_ROOM, Math.floor((extraForTitles - seekInset) / 2)));
  const lowerPaddingTop = Math.max(
    MIN_PAD_TOP,
    Math.min(TEXT_ROOM + seekInset, extraForTitles - lowerGap),
  );
  const coverSize = Math.round(
    Math.max(160, Math.min(width, available - lowerContent - MIN_PAD_TOP - MIN_GAP)),
  );
  const coverHeight = coverSize;
  // The bar's own file, which is already decoded: the flight draws that one.
  const barCover = artworkUri(player?.artwork, PLAYER_BAR_ARTWORK_SIZE);
  // The neighbours show their full covers, as the current one does: the one
  // swiped in is already decoded when it becomes the current one. Their
  // placeholder is the file their row draws.
  const slotOf = (
    position: number,
    artwork: ArtworkDto | null | undefined,
    placeholder = artworkUri(artwork, ROW_ARTWORK_SIZE),
  ): Slot => ({ key: `t${position}`, uri: artworkUri(artwork, coverSize), placeholder });
  const neighbour = (position: number | null): Slot | null =>
    tracklist == null || position == null ? null : slotOf(position, entryAt(tracklist, position)?.artwork);
  const previousSlot = neighbour(previousPosition);
  // The current cover is the entry at the head, as its neighbours are: a new
  // track's player comes before its tracklist, and the cover changes once,
  // with the head. The player's, while that entry's page is not loaded. Its
  // placeholder is the bar's file when the page grew out of the bar: that is
  // the one on screen.
  const headEntry = tracklist != null && head != null ? entryAt(tracklist, head) : null;
  const headSlot =
    head != null && headEntry != null
      ? slotOf(head, headEntry.artwork, frame != null && headEntry.id === trackId ? barCover : undefined)
      : null;
  const nextSlot = neighbour(nextPosition);

  // Where the page starts: its top on the bar's, or under the screen.
  const from = frame != null && origin != null ? frame.bar.y - origin.y : (pageHeight ?? windowHeight);
  const startColor = frame != null ? colors.surface : colors.background;
  // What of the page is drawn: from its top down to the bar's bottom at the
  // start, so that the tab bar stays, and to the screen's bottom once grown.
  const fullHeight = pageHeight ?? windowHeight;
  const barBottom = frame != null && origin != null ? frame.bar.y + frame.bar.height - origin.y : fullHeight;
  const clipStyle = useAnimatedStyle(() => ({
    height: barBottom + (fullHeight - barBottom) * grow.get(),
  }));
  // Grown, the page follows the finger; shrinking, it goes from there to the bar.
  const pageStyle = useAnimatedStyle(() => ({
    opacity: ready.get(),
    transform: [{ translateY: dragY.get() * grow.get() + (1 - grow.get()) * from }],
  }));
  // The page's background goes from the bar's color to its own.
  const background = useDerivedValue(() =>
    interpolateColor(grow.get(), [0, 0.5], [startColor, colors.background]),
  );
  // The page's own content comes in once the bar has faded.
  const grown = frame != null;
  const content = useDerivedValue(() =>
    grown ? interpolate(grow.get(), [0.35, 1], [0, 1], "clamp") : 1,
  );
  // The room over the cover goes as the page is dragged down.
  const room = useDerivedValue(() => interpolate(dragY.get(), [0, TOP_FADE], [1, 0], "clamp"));
  // The background is in two parts: the room over the cover, with the down
  // button, and the rest.
  const bodyStyle = useAnimatedStyle(() => ({ backgroundColor: background.get() }));
  const roomStyle = useAnimatedStyle(() => ({ backgroundColor: background.get(), opacity: room.get() }));
  const contentStyle = useAnimatedStyle(() => ({ opacity: content.get() }));
  const topStyle = useAnimatedStyle(() => ({ opacity: content.get() * room.get() }));
  const barStyle = useAnimatedStyle(() => ({
    opacity: interpolate(grow.get(), [0, 0.3], [1, 0], "clamp"),
  }));
  // While the page grows, a copy of the cover flies from the bar's artwork;
  // the real one shows once it has landed.
  const flight =
    frame != null && origin != null
      ? {
          fromX: frame.artwork.x - origin.x,
          fromY: frame.artwork.y - frame.bar.y,
          toX: edges.left + (width - coverSize) / 2,
          toY: edges.top + PLAYER_TOP_HEIGHT,
          fromScale: frame.artwork.width / coverSize,
        }
      : null;
  const pagerStyle = useAnimatedStyle(() => ({
    opacity: flight == null || grow.get() >= 1 ? 1 : 0,
  }));
  const flightStyle = useAnimatedStyle(() => {
    if (flight == null) return { opacity: 0 };
    const g = grow.get();
    const scale = flight.fromScale + (1 - flight.fromScale) * g;
    return {
      opacity: g < 1 || covered.get() === 0 ? 1 : 0,
      height: coverSize,
      borderRadius: (BAR_ARTWORK_RADIUS / flight.fromScale) * (1 - g),
      transform: [
        { translateX: flight.fromX + (flight.toX - flight.fromX) * g },
        { translateY: flight.fromY + (flight.toY - flight.fromY) * g },
        { scale },
      ],
    };
  });

  return (
    // The screen is see-through: dragged down, the page uncovers the tabs.
    <View
      ref={screen}
      style={styles.screen}
      onLayout={(event) => {
        setPageHeight(event.nativeEvent.layout.height);
        screen.current?.measureInWindow((x, y) => setOrigin({ x, y }));
      }}
    >
      <Animated.View style={[styles.clip, clipStyle]} pointerEvents={interactive ? "auto" : "none"}>
      <Animated.View
        style={[
          {
            height: fullHeight,
            paddingTop: edges.top,
            paddingBottom: edges.bottom,
            paddingLeft: edges.left,
            paddingRight: edges.right,
          },
          pageStyle,
        ]}
      >
        <Animated.View pointerEvents="none" style={[styles.room, { height: edges.top + PLAYER_TOP_HEIGHT }, roomStyle]} />
        <Animated.View pointerEvents="none" style={[styles.body, { top: edges.top + PLAYER_TOP_HEIGHT }, bodyStyle]} />
        {/* The swipes take the cover, or the whole page when nothing plays:
            there is no other way to close it. */}
        <GestureDetector gesture={gesture}>
          <View collapsable={false} style={!hasTrack && styles.empty}>
            <Animated.View style={[styles.top, topStyle]}>
              <PlayerClose onPress={shrinkAndClose} />
            </Animated.View>
            {hasTrack && !landed ? <View style={{ height: coverHeight }} /> : null}
            {hasTrack && landed ? (
              <Animated.View style={pagerStyle}>
              <CoverPager
                scrollX={scrollX}
                pageIndex={pageIndex}
                width={width}
                height={coverHeight}
                previous={held == null ? previousSlot : null}
                current={
                  held
                    ? held.slot
                    : (headSlot ?? {
                        key: `t${head}`,
                        uri: artworkUri(player.artwork, coverSize),
                        placeholder: barCover,
                      })
                }
                next={held == null ? nextSlot : null}
                onCurrentDisplay={showCovered}
              />
              </Animated.View>
            ) : hasTrack ? null : (
              <View style={styles.emptyMessage}>
                <Text style={styles.emptyText}>Nothing is playing.</Text>
              </View>
            )}
          </View>
        </GestureDetector>

        {hasTrack ? (
          <Animated.View style={[styles.lower, { paddingTop: lowerPaddingTop, gap: lowerGap }, contentStyle]}>
            <View style={styles.titles}>
              {/* Cut where it is too long; a tap makes it go by. */}
              <MarqueeText text={player.title} lineHeight={TITLE_LINE} style={styles.title} />
              <Text numberOfLines={1} style={styles.byline}>
                {/* One link per artist, joined as the core writes them: ", " and " & " before the last. */}
                {player.artists.map((artist, index) => (
                  <React.Fragment key={artist.id}>
                    {index === 0 ? "" : index === player.artists.length - 1 ? " & " : ", "}
                    <PageLink
                      text={artist.name}
                      label="Go to artist"
                      onPress={() => onOpenPage({ kind: "artist", id: artist.id }, artist.name)}
                    />
                  </React.Fragment>
                ))}
                {player.album ? (
                  <>
                    <Text style={styles.separator}>{"\u00a0—\u00a0"}</Text>
                    <PageLink
                      text={player.album}
                      style={styles.album}
                      label="Go to album"
                      onPress={
                        player.albumId != null
                          ? () =>
                              onOpenPage(
                                { kind: "album", id: player.albumId! },
                                player.album!,
                                player.trackId ?? undefined,
                              )
                          : null
                      }
                    />
                  </>
                ) : null}
              </Text>
            </View>

            <SeekBar player={player} compact={compact} />
          </Animated.View>
        ) : null}
        {/* At the bottom, where the Tracklist has it. */}
        {hasTrack ? (
          <Animated.View style={contentStyle}>
            <Transport
              player={player}
              onTracklist={onOpenTracklist}
              tracklistShown={false}
              onOpenPage={onOpenPage}
              compact={compact}
            />
          </Animated.View>
        ) : null}
        {frame != null ? (
          <Animated.View
            pointerEvents="none"
            style={[styles.bar, { left: frame.bar.x - (origin?.x ?? 0), width: frame.bar.width }, barStyle]}
          >
            <PlayerBar inert />
          </Animated.View>
        ) : null}
        {flight != null && hasTrack ? (
          <Animated.View
            pointerEvents="none"
            style={[styles.flight, { width: coverSize }, flightStyle]}
          >
            {barCover ? (
              // React Native's image, as the bar's: its decoded artwork is there.
              <NativeImage source={{ uri: barCover }} style={{ width: coverSize, height: coverSize }} />
            ) : null}
          </Animated.View>
        ) : null}
      </Animated.View>
      </Animated.View>
    </View>
  );
}

/**
 * The artist or the album, inside the line that holds both: a tap opens its
 * page, when it has one.
 */
function PageLink({
  text,
  style,
  label,
  onPress,
}: {
  text: string;
  style?: object;
  label: string;
  onPress: (() => void) | null;
}) {
  return onPress ? (
    <Text accessibilityRole="link" accessibilityLabel={`${label}: ${text}`} onPress={onPress} style={style}>
      {text}
    </Text>
  ) : (
    <Text style={style}>{text}</Text>
  );
}

/**
 * A cover, and a smaller one to show while it decodes. `key` is its place in
 * the tracklist: a cover keeps its image as it slides from beside to the
 * middle, and from the middle to beside, so that it is not loaded again.
 */
type Slot = { key: string; uri: string | null; placeholder: string | null };

/**
 * The previous, current and next covers in a 3-slot virtual ring around
 * `pageIndex`; `scrollX` slides them cumulatively with the finger. When
 * `pageIndex` increments or decrements on a swipe, the swiped-in cover keeps
 * its exact ring slot, React key, and GPU translateX (0) with zero native view
 * mutations or non-atomic drag resets.
 */
function CoverPager({
  scrollX,
  pageIndex,
  width,
  height,
  previous,
  current,
  next,
  onCurrentDisplay,
}: {
  scrollX: SharedValue<number>;
  pageIndex: number;
  width: number;
  height: number;
  previous: Slot | null;
  current: Slot;
  next: Slot | null;
  /** The current cover is on screen, or could not be. */
  onCurrentDisplay: () => void;
}) {
  const ring: { index: number; slot: Slot | null; isCurrent: boolean }[] = new Array(3);
  const entries: [number, Slot | null, boolean][] = [
    [pageIndex - 1, previous, false],
    [pageIndex, current, true],
    [pageIndex + 1, next, false],
  ];
  for (const [index, slot, isCurrent] of entries) {
    ring[((index % 3) + 3) % 3] = { index, slot, isCurrent };
  }
  return (
    <View style={{ width, height, overflow: "hidden" }}>
      {ring.map((item, ringId) => (
        <CoverSlot
          key={ringId}
          index={item.index}
          scrollX={scrollX}
          width={width}
          height={height}
          slot={item.slot}
          onDisplay={item.isCurrent ? onCurrentDisplay : undefined}
        />
      ))}
    </View>
  );
}

function CoverSlot({
  index,
  scrollX,
  width,
  height,
  slot,
  onDisplay,
}: {
  index: number;
  scrollX: SharedValue<number>;
  width: number;
  height: number;
  slot: Slot | null;
  onDisplay?: () => void;
}) {
  const styles = useStyles();
  const style = useAnimatedStyle(() => ({
    transform: [{ translateX: index * width + scrollX.get() }],
  }));
  return (
    <Animated.View style={[styles.coverSlot, { width, height }, style]}>
      {slot ? (
        <Cover
          key={slot.key}
          uri={slot.uri}
          placeholder={slot.placeholder}
          size={height}
          onDisplay={onDisplay}
        />
      ) : null}
    </Animated.View>
  );
}

/** A square cover across its page: never crops square artwork. */
const Cover = React.memo(function Cover({
  uri,
  placeholder,
  size,
  onDisplay,
}: {
  uri: string | null;
  placeholder: string | null;
  size: number;
  onDisplay?: () => void;
}) {
  const colors = useColors();
  const styles = useStyles();
  // Latch `placeholder` per cover URI so a cover that was a tracklist
  // neighbour and becomes the active player does not change `placeholder`
  // on an already-decoded cover and trigger an expo-image reload.
  const [latched, setLatched] = useState({ uri, placeholder });
  if (latched.uri !== uri) {
    setLatched({ uri, placeholder });
  }
  const stablePlaceholder = latched.uri === uri ? latched.placeholder : placeholder;
  const source = useMemo(() => (uri ? { uri } : undefined), [uri]);
  const placeholderSource = useMemo(
    () => (stablePlaceholder && stablePlaceholder !== uri ? { uri: stablePlaceholder } : undefined),
    [stablePlaceholder, uri],
  );
  return source ? (
    <Image
      accessibilityIgnoresInvertColors
      source={source}
      placeholder={placeholderSource}
      placeholderContentFit="cover"
      contentFit="cover"
      contentPosition="center"
      cachePolicy="memory-disk"
      onDisplay={onDisplay}
      // A cover that cannot load leaves its square: what flew in goes all the same.
      onError={onDisplay}
      style={[styles.cover, { width: size, height: size }]}
    />
  ) : (
    <View accessible={false} style={[styles.cover, { width: size, height: size }]}>
      <SharedIcon name="waveform" size={size / 3} color={colors.faint} />
    </View>
  );
});

const useStyles = makeStyles((colors) => ({
  screen: { flex: 1 },
  // Absolute, for its height to cut the page: the page keeps the screen's.
  clip: { position: "absolute", top: 0, left: 0, right: 0, overflow: "hidden" },
  room: { position: "absolute", top: 0, left: 0, right: 0 },
  body: { position: "absolute", left: 0, right: 0, bottom: 0 },
  bar: { position: "absolute", top: 0 },
  // Scaled from its top left corner, which flies from the bar's artwork's.
  flight: {
    position: "absolute",
    top: 0,
    left: 0,
    overflow: "hidden",
    backgroundColor: colors.raised,
    transformOrigin: "top left",
  },
  top: { height: PLAYER_TOP_HEIGHT, alignItems: "center", justifyContent: "center" },
  // At a fixed place under the cover; what room is left goes above the transport.
  // The seek bar's touch area is empty over its thumb: the room above the
  // text matches what is seen under it.
  lower: { flex: 1, paddingHorizontal: 24 },
  coverSlot: {
    position: "absolute",
    top: 0,
    left: 0,
    alignItems: "center",
  },
  cover: {
    backgroundColor: colors.raised,
    alignItems: "center",
    justifyContent: "center",
  },
  titles: { height: TITLES_HEIGHT, gap: TITLES_GAP },
  title: {
    color: colors.text,
    fontSize: 22,
    lineHeight: TITLE_LINE,
    fontWeight: "700",
    letterSpacing: -0.2,
  },
  byline: { color: colors.secondary, fontSize: 16, lineHeight: BYLINE_LINE },
  separator: { color: colors.faint },
  album: { color: colors.muted },
  empty: { flex: 1 },
  emptyMessage: { flex: 1, alignItems: "center", justifyContent: "center" },
  emptyText: { color: colors.muted, fontSize: 14 },
}));
