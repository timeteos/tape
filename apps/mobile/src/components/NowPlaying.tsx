import { useEffect, useLayoutEffect, useState } from "react";
import { Platform, Pressable, useWindowDimensions, View } from "react-native";
import { Text } from "./Text";
import { Image } from "expo-image";
import { GestureDetector } from "react-native-gesture-handler";
import Animated, { useAnimatedStyle, type SharedValue } from "react-native-reanimated";
import { useSafeAreaInsets } from "react-native-safe-area-context";

import type { RepeatDto } from "tape-mobile-bridge";
import { act } from "@/src/components/Downloads";
import { CatalogMenu, menuAt, type MenuTarget } from "./CatalogMenu";
import type { CatalogPageTarget } from "./CatalogPage";
import { tapeMobileClient } from "@/src/tape/client";
import { imageUri, useApp } from "@/src/tape/useAppSnapshot";
import SeekBar from "./SeekBar";
import SharedIcon from "./SharedIcon";
import { entryAt } from "./Tracklist";
import { usePlayerSwipes, type SwipeDirection } from "./usePlayerSwipes";
import { makeStyles, useColors } from "./theme";

const HEADER_HEIGHT = 48;
/** What the titles, seek bar and transport need under the cover, gaps at their least. */
const LOWER_MIN = 270;
/** How long the swiped-in cover stays when the core's update does not come. */
const HOLD_MS = 2000;

/**
 * The track a swipe went to, until the core says it plays: its cover stays.
 * `from` is where the tracklist was (head, queue, track), so that a swipe to
 * another occurrence of the same track is seen to land too.
 */
type Held = { from: string; artwork: string | null };

/**
 * The Now playing page: the track, its seek bar and the transport. Its
 * artist and album open their pages; its tag button opens the track's tags.
 */
export default function NowPlaying({
  onClose,
  onDismissed,
  onOpenTracklist,
  onOpenPage,
}: {
  onClose: () => void;
  /** The page was swiped out of the screen: there is nothing left to animate. */
  onDismissed: () => void;
  onOpenTracklist: () => void;
  onOpenPage: (page: CatalogPageTarget) => void;
}) {
  const colors = useColors();
  const styles = useStyles();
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
  const [menu, setMenu] = useState<MenuTarget | null>(null);
  const playing = player?.status === "playing";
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
  const at = `${head}:${tracklist?.totalCount ?? 0}:${trackId}`;
  // The core's update arrived: the held cover is the playing one now.
  if (held != null && held.from !== at) setHeld(null);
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
  const previousArtwork =
    tracklist && previousPosition != null ? (entryAt(tracklist, previousPosition)?.artworkPath ?? null) : null;
  const nextArtwork =
    tracklist && nextPosition != null ? (entryAt(tracklist, nextPosition)?.artworkPath ?? null) : null;

  const onSwipe = (direction: SwipeDirection) => {
    const target = direction === "next" ? nextPosition : previousPosition;
    if (target == null || tracklistVersion == null) {
      // The tracklist changed under the finger: the covers go back.
      dragX.set(0);
      return;
    }
    setHeld({
      from: at,
      artwork: direction === "next" ? nextArtwork : previousArtwork,
    });
    // A swipe picks the track beside, as a tap on it in the tracklist does, and
    // plays it: never a restart, as the Previous button does past the first seconds.
    act(async () => {
      try {
        await tapeMobileClient.activateTracklistEntry(tracklistVersion, target);
      } catch (error) {
        setHeld(null);
        throw error;
      }
    });
  };

  const bounds = pageHeight ?? windowHeight;
  const { gesture, dragX, dragY } = usePlayerSwipes({
    pageWidth: width,
    pageHeight: bounds,
    hasPrevious: previousPosition != null && held == null,
    hasNext: nextPosition != null && held == null,
    enabled: held == null,
    onSwipe,
    onClose: onDismissed,
  });
  // The covers settle back to the middle once the swiped-in one is the held one.
  useLayoutEffect(() => {
    if (held != null) dragX.set(0);
  }, [held, dragX]);
  const pageStyle = useAnimatedStyle(() => ({ transform: [{ translateY: dragY.get() }] }));

  // The cover spans the screen; it gives up height only where the rest would not fit.
  const coverSize = Math.round(
    Math.max(160, Math.min(width, (pageHeight ?? Infinity) - edges.top - edges.bottom - HEADER_HEIGHT - LOWER_MIN)),
  );

  return (
    // The screen is see-through: dragged down, the page uncovers the tabs.
    <View style={styles.screen}>
      <Animated.View
        style={[
          styles.page,
          { paddingTop: edges.top, paddingBottom: edges.bottom, paddingLeft: edges.left, paddingRight: edges.right },
          pageStyle,
        ]}
        onLayout={(event) => setPageHeight(event.nativeEvent.layout.height)}
      >
        <GestureDetector gesture={gesture}>
          <View collapsable={false}>
            <View style={styles.header}>
              <Pressable
                accessibilityRole="button"
                accessibilityLabel="Close the player"
                onPress={onClose}
                style={({ pressed }) => [styles.headerButton, pressed && styles.pressed]}
              >
                <SharedIcon name="chevronDown" size={26} />
              </Pressable>
              <Text accessibilityRole="header" style={styles.headerTitle}>
                Now playing
              </Text>
              <Pressable
                accessibilityRole="button"
                accessibilityLabel="Tracklist"
                onPress={onOpenTracklist}
                style={({ pressed }) => [styles.headerButton, pressed && styles.pressed]}
              >
                <SharedIcon name="queue" size={22} />
              </Pressable>
            </View>
            {hasTrack ? (
              <CoverPager
                dragX={dragX}
                width={width}
                size={coverSize}
                previous={held == null && previousPosition != null ? { artwork: previousArtwork } : null}
                current={
                  held
                    ? { artwork: held.artwork }
                    : { artwork: player.coverPath ?? player.artworkPath, placeholder: player.artworkPath }
                }
                next={held == null && nextPosition != null ? { artwork: nextArtwork } : null}
              />
            ) : null}
          </View>
        </GestureDetector>

        {hasTrack ? (
          <View style={styles.lower}>
            <View style={styles.titleRow}>
              <View style={styles.titles}>
                <Text numberOfLines={2} style={styles.title}>
                  {player.title}
                </Text>
                <PageLink
                  text={player.artist}
                  style={styles.artist}
                  label="Go to artist"
                  onPress={
                    player.artistId != null
                      ? () => onOpenPage({ kind: "artist", id: player.artistId!, title: player.artist })
                      : null
                  }
                />
                {player.album ? (
                  <PageLink
                    text={player.album}
                    style={styles.album}
                    label="Go to album"
                    onPress={
                      player.albumId != null
                        ? () =>
                            onOpenPage({
                              kind: "album",
                              id: player.albumId!,
                              title: player.album!,
                              highlightTrackId: player.trackId ?? undefined,
                            })
                        : null
                    }
                  />
                ) : null}
              </View>
              <Pressable
                accessibilityRole="button"
                accessibilityLabel="Tags"
                onPress={(event) =>
                  setMenu({
                    ...menuAt(
                      {
                        kind: "track",
                        id: player.trackId!,
                        title: player.title,
                        artist: player.artist,
                        album: player.album ?? "",
                        albumId: player.albumId,
                        artistId: player.artistId,
                        artworkPath: player.artworkPath,
                      },
                      event,
                    ),
                    start: "tags",
                  })
                }
                style={({ pressed }) => [styles.headerButton, pressed && styles.pressed]}
              >
                <SharedIcon name="tag" size={22} />
              </Pressable>
            </View>

            <SeekBar player={player} />

            <View style={styles.controls}>
              <Pressable
                accessibilityRole="button"
                accessibilityLabel="Previous track"
                // The core restarts the track instead when it is past its first seconds.
                onPress={() => act(() => tapeMobileClient.previousTrack())}
                style={({ pressed }) => [styles.control, pressed && styles.pressed]}
              >
                <SharedIcon name="previous" size={28} />
              </Pressable>
              <Pressable
                accessibilityRole="button"
                accessibilityLabel={playing ? "Pause" : "Play"}
                onPress={() => act(() => tapeMobileClient.togglePlayback())}
                style={({ pressed }) => [styles.toggle, pressed && styles.pressed]}
              >
                <SharedIcon
                  name={playing ? "pause" : "play"}
                  size={32}
                  color={colors.background}
                />
              </Pressable>
              <Pressable
                accessibilityRole="button"
                accessibilityLabel="Next track"
                onPress={() => act(() => tapeMobileClient.nextTrack())}
                style={({ pressed }) => [styles.control, pressed && styles.pressed]}
              >
                <SharedIcon name="next" size={28} />
              </Pressable>
            </View>
          </View>
        ) : (
          <View style={styles.empty}>
            <Text style={styles.emptyText}>Nothing is playing.</Text>
          </View>
        )}
      </Animated.View>
      <CatalogMenu target={menu} onOpen={onOpenPage} onClose={() => setMenu(null)} />
    </View>
  );
}

/** The artist or the album: a tap opens its page, when it has one. */
function PageLink({
  text,
  style,
  label,
  onPress,
}: {
  text: string;
  style: object;
  label: string;
  onPress: (() => void) | null;
}) {
  const styles = useStyles();
  return onPress ? (
    <Pressable
      accessibilityRole="link"
      accessibilityLabel={`${label}: ${text}`}
      hitSlop={6}
      onPress={onPress}
      style={({ pressed }) => [styles.link, pressed && styles.pressed]}
    >
      <Text numberOfLines={1} style={style}>
        {text}
      </Text>
    </Pressable>
  ) : (
    <Text numberOfLines={1} style={style}>
      {text}
    </Text>
  );
}

/** A cover, and a smaller one to show while it decodes. */
type Slot = { artwork: string | null; placeholder?: string | null };

/**
 * The previous, current and next covers side by side, the current one in the
 * middle of the page; `dragX` slides them with the finger. A missing
 * neighbour (`null`) leaves its page empty.
 */
function CoverPager({
  dragX,
  width,
  size,
  previous,
  current,
  next,
}: {
  dragX: SharedValue<number>;
  width: number;
  size: number;
  previous: Slot | null;
  current: Slot;
  next: Slot | null;
}) {
  const style = useAnimatedStyle(() => ({ transform: [{ translateX: dragX.get() }] }));
  return (
    <View style={{ width, height: size, overflow: "hidden" }}>
      <Animated.View style={[{ width: width * 3, height: size, left: -width, flexDirection: "row" }, style]}>
        {[previous, current, next].map((slot, i) => (
          <View key={i} style={{ width, height: size, alignItems: "center" }}>
            {slot ? <Cover artwork={slot.artwork} placeholder={slot.placeholder ?? null} size={size} /> : null}
          </View>
        ))}
      </Animated.View>
    </View>
  );
}

function Cover({
  artwork,
  placeholder,
  size,
}: {
  artwork: string | null;
  placeholder: string | null;
  size: number;
}) {
  const colors = useColors();
  const styles = useStyles();
  return artwork ? (
    <Image
      accessibilityIgnoresInvertColors
      source={{ uri: imageUri(artwork) }}
      placeholder={placeholder && placeholder !== artwork ? { uri: imageUri(placeholder) } : undefined}
      placeholderContentFit="cover"
      contentFit="cover"
      style={[styles.cover, { width: size, height: size }]}
    />
  ) : (
    <View accessible={false} style={[styles.cover, { width: size, height: size }]}>
      <SharedIcon name="waveform" size={size / 3} color={colors.faint} />
    </View>
  );
}

const useStyles = makeStyles((colors) => ({
  screen: { flex: 1 },
  page: { flex: 1, backgroundColor: colors.background },
  header: {
    flexDirection: "row",
    alignItems: "center",
    justifyContent: "space-between",
    height: HEADER_HEIGHT,
    paddingHorizontal: 8,
  },
  headerButton: {
    width: 44,
    height: 44,
    alignItems: "center",
    justifyContent: "center",
  },
  headerTitle: { color: colors.secondary, fontSize: 13, fontWeight: "600" },
  lower: { flex: 1, paddingHorizontal: 24, justifyContent: "space-evenly" },
  cover: {
    backgroundColor: colors.raised,
    alignItems: "center",
    justifyContent: "center",
  },
  titleRow: { flexDirection: "row", alignItems: "center", gap: 8 },
  titles: { flex: 1, gap: 4 },
  link: { alignSelf: "flex-start", maxWidth: "100%" },
  title: {
    color: colors.text,
    fontSize: 22,
    fontWeight: "700",
    letterSpacing: -0.2,
  },
  artist: { color: colors.secondary, fontSize: 16 },
  album: { color: colors.muted, fontSize: 14 },
  controls: {
    flexDirection: "row",
    alignItems: "center",
    justifyContent: "center",
    gap: 16,
  },
  control: {
    width: 56,
    height: 56,
    alignItems: "center",
    justifyContent: "center",
  },
  toggle: {
    width: 72,
    height: 72,
    borderRadius: 36,
    backgroundColor: colors.text,
    alignItems: "center",
    justifyContent: "center",
  },
  empty: { flex: 1, alignItems: "center", justifyContent: "center" },
  emptyText: { color: colors.muted, fontSize: 14 },
  pressed: { opacity: 0.6 },
}));
