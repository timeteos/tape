import { useCallback, useEffect, useLayoutEffect, useRef, useState } from "react";
import { Stack, useRouter } from "expo-router";
import {
  ActivityIndicator,
  Pressable,
  ScrollView,
  useWindowDimensions,
  View,
  type AccessibilityActionEvent,
} from "react-native";
import * as Haptics from "expo-haptics";
import { Image } from "expo-image";
import {
  GestureDetector,
  useCompetingGestures,
  usePanGesture,
  useTapGesture,
} from "react-native-gesture-handler";
import Animated, { useAnimatedStyle, useSharedValue } from "react-native-reanimated";
import { useSafeAreaInsets } from "react-native-safe-area-context";
import { scheduleOnRN } from "react-native-worklets";
import type { DuelOutcomeDto } from "tape-mobile-bridge";

import { SheetPull, useSettingsSheet } from "@/src/components/SettingsSheet";
import SharedIcon from "@/src/components/SharedIcon";
import { Text } from "@/src/components/Text";
import { fonts, makeStyles, useColors } from "@/src/components/theme";
import { artworkUri } from "@/src/tape/artwork";
import { tapeMobileClient } from "@/src/tape/client";
import { formatTime, plural } from "@/src/tape/format";
import type { RankedTrackDto, RankingDto } from "@/src/tape/types";
import { errorMessage, useApp } from "@/src/tape/useAppSnapshot";

const PADDING = 16;
/** The room for "or" between the two cards of a duel. */
const BETWEEN = 36;
/** Preview bar geometry, matching desktop's 36pt waveform touch area and floating time tip. */
const SCRUB_HEIGHT = 36;
const SCRUB_TRACK_HEIGHT = 6;
const SCRUB_THUMB = 14;
const TIP_WIDTH = 44;
const SCRUB_STEP_MS = 10_000;
const SCRUB_SETTLE_MS = 600;

/** "1520 · 3 duels", or "unrated" before its first duel: as the desktop's. */
function ratingLabel(track: RankedTrackDto) {
  return track.rating == null ? "unrated" : `${track.rating} · ${plural(track.duels, "duel")}`;
}

/** Sends a library command; a failure shows on the page. */
type Send = (command: Parameters<typeof tapeMobileClient.dispatchLibrary>[0]) => void;

/**
 * The desktop's Ranking: a duel between two tracks, a tap on one preferring
 * it, then the tracks ranked by the Elo ratings the duels give. Opening it
 * draws a new duel; each decision draws the next. A track on this phone can
 * be listened to before choosing, by a player of its own: playback pauses,
 * its tracklist stays. Leaving the page stops it.
 */
export default function RankingScreen() {
  const colors = useColors();
  const styles = useStyles();
  const router = useRouter();
  const insets = useSafeAreaInsets();
  const sheet = useSettingsSheet();
  const app = useApp();
  const view = app?.ranking ?? null;
  // The core reports a command that failed once queued in the status: the
  // page shows it as the other screens do.
  const lastError = app?.status.lastError ?? null;
  const [error, setError] = useState<string | null>(null);
  /**
   * A decision sent: the ranking it was made on and the status error then.
   * The duel waits until either changes: the next duel came, even the same
   * pair again, or the decision failed.
   */
  const [decided, setDecided] = useState<{ on: RankingDto; lastError: string | null } | null>(null);

  const send: Send = (command) => {
    tapeMobileClient.dispatchLibrary(command).catch((failure) => setError(errorMessage(failure)));
  };
  // Commands wait for the library: opened during startup, the page asks once it is open.
  const ready = app != null;
  useEffect(() => {
    if (!ready) return;
    tapeMobileClient.dispatchLibrary({ kind: "showRanking" }).catch((failure) => setError(errorMessage(failure)));
    return () => {
      void tapeMobileClient.dispatchLibrary({ kind: "stopDuelPreview" }).catch(() => {});
    };
  }, [ready]);

  const duel = view?.duel ?? null;
  const busy = decided != null && decided.on === view && decided.lastError === lastError;
  const decide = (outcome: DuelOutcomeDto) => {
    if (duel == null || view == null || busy) return;
    setError(null);
    setDecided({ on: view, lastError });
    tapeMobileClient
      .dispatchLibrary({ kind: "decideDuel", left: duel.left.id, right: duel.right.id, outcome })
      .catch((failure) => {
        setDecided(null);
        setError(errorMessage(failure));
      });
  };
  const shownError = error ?? lastError;

  return (
    <View style={styles.screen}>
      {/* Keep edge swipe-back while preventing iOS 26+ full-screen swipe-back from stealing horizontal scrubs. */}
      <Stack.Screen options={{ fullScreenGestureEnabled: false }} />
      <SheetPull>
        <View style={styles.topBar}>
          <Pressable
            accessibilityRole="button"
            accessibilityLabel="Back to Settings"
            hitSlop={8}
            onPress={() => router.back()}
            style={({ pressed }) => [styles.back, pressed && styles.pressed]}
          >
            <SharedIcon name="chevronLeft" size={20} />
            <Text style={styles.backText}>Settings</Text>
          </Pressable>
        </View>
      </SheetPull>
      <ScrollView {...sheet.scroll} contentContainerStyle={[styles.content, { paddingBottom: 40 + insets.bottom }]}>
        <View style={styles.titleRow}>
          <Text accessibilityRole="header" style={styles.title}>Ranking</Text>
          {app ? (
            <Pressable
              accessibilityRole="switch"
              accessibilityLabel="Duels from tracks on this phone only"
              accessibilityState={{ checked: app.duelLocalOnly }}
              hitSlop={8}
              onPress={() => send({ kind: "setDuelLocalOnly", on: !app.duelLocalOnly })}
              style={({ pressed }) => [styles.chip, app.duelLocalOnly && styles.chipOn, pressed && styles.pressed]}
            >
              {app.duelLocalOnly ? <SharedIcon name="check" size={12} color={colors.onAccent} /> : null}
              <Text style={[styles.chipText, app.duelLocalOnly && styles.chipTextOn]}>On this phone</Text>
            </Pressable>
          ) : null}
        </View>
        {shownError ? <Text accessibilityRole="alert" style={styles.error}>{shownError}</Text> : null}
        {view == null || !view.loaded ? (
          shownError ? null : <ActivityIndicator accessibilityLabel="Loading" color={colors.text} />
        ) : (
          <>
            {duel ? (
              <Duel duel={duel} busy={busy} onDecide={decide} send={send} />
            ) : (
              <Text style={styles.muted}>
                {app?.duelLocalOnly
                  ? "A duel needs at least two tracks on this phone."
                  : "A duel needs at least two tracks in the library."}
              </Text>
            )}
            <View style={styles.sectionHeader}>
              <Text accessibilityRole="header" style={styles.section}>Ranking</Text>
              <Text style={styles.small}>
                {view.rated} rated · {plural(view.duels, "duel")}
              </Text>
            </View>
            {view.ranking.length === 0 ? (
              <Text style={styles.muted}>No track is rated yet: decide a duel to start the ranking.</Text>
            ) : (
              <View style={styles.card}>
                {view.ranking.map((track, index) => (
                  <RankedRow key={track.id} track={track} index={index} />
                ))}
              </View>
            )}
            {view.rated > view.ranking.length ? (
              <Text style={styles.small}>
                The {view.ranking.length} best of {view.rated} rated tracks.
              </Text>
            ) : null}
          </>
        )}
      </ScrollView>
    </View>
  );
}

/** The question, the two tracks side by side, each chosen by a tap, and the draw. */
function Duel({
  duel,
  busy,
  onDecide,
  send,
}: {
  duel: NonNullable<RankingDto["duel"]>;
  busy: boolean;
  onDecide: (outcome: DuelOutcomeDto) => void;
  send: Send;
}) {
  const styles = useStyles();
  const { width } = useWindowDimensions();
  const cover = Math.floor((width - 2 * PADDING - BETWEEN) / 2);
  return (
    <View style={[styles.duel, busy && styles.stale]}>
      <View style={styles.question}>
        <Text style={styles.questionText}>Which do you prefer?</Text>
        <Text style={styles.small}>Each choice moves both tracks in the ranking.</Text>
      </View>
      <View style={styles.sides}>
        <Side track={duel.left} size={cover} disabled={busy} onPress={() => onDecide("left")} send={send} />
        <View style={[styles.or, { height: cover }]}>
          <Text style={styles.orText}>or</Text>
        </View>
        <Side track={duel.right} size={cover} disabled={busy} onPress={() => onDecide("right")} send={send} />
      </View>
      <Pressable
        accessibilityRole="button"
        accessibilityState={{ disabled: busy }}
        disabled={busy}
        onPress={() => onDecide("draw")}
        style={({ pressed }) => [styles.draw, pressed && styles.pressed]}
      >
        <Text style={styles.drawText}>Can’t decide</Text>
      </Pressable>
    </View>
  );
}

/**
 * A track of the duel: its cover, title, artist and rating, a tap preferring
 * it; then, apart under it so that a tap meant for it never votes, its
 * desktop-style preview player (full-width scrub bar over time · play · duration).
 */
function Side({
  track,
  size,
  disabled,
  onPress,
  send,
}: {
  track: RankedTrackDto;
  size: number;
  disabled: boolean;
  onPress: () => void;
  send: Send;
}) {
  const styles = useStyles();
  const uri = artworkUri(track.artwork, size);
  const box = { width: size, height: size };
  const playing = track.previewPlaying;
  return (
    <View style={{ width: size }}>
      <Pressable
        accessibilityRole="button"
        accessibilityLabel={`Prefer ${track.title} by ${track.artist}, ${ratingLabel(track)}`}
        accessibilityState={{ disabled }}
        disabled={disabled}
        onPress={onPress}
        style={({ pressed }) => pressed && styles.pressed}
      >
        {uri ? (
          <Image source={{ uri }} transition={120} style={[styles.cover, box, playing && styles.coverPlaying]} />
        ) : (
          <View style={[styles.cover, box, playing && styles.coverPlaying]} />
        )}
        <View style={styles.caption}>
          <Text numberOfLines={1} style={styles.sideTitle}>{track.title}</Text>
          <Text numberOfLines={1} style={styles.sideArtist}>{track.artist}</Text>
          <Text style={styles.rating}>{ratingLabel(track)}</Text>
        </View>
      </Pressable>
      {track.local ? (
        <Preview key={track.id} track={track} width={size} send={send} />
      ) : (
        <View style={styles.notHereWrap}>
          <Text style={styles.faint}>Not on this phone</Text>
        </View>
      )}
    </View>
  );
}

/**
 * Where a duel track's preview is, moving while it plays. Resets elapsed time
 * whenever the core publishes a new `previewMs` or play state.
 */
function usePreviewMs(track: RankedTrackDto) {
  const [tick, setTick] = useState<{ anchor: number; elapsed: number }>({
    anchor: track.previewMs,
    elapsed: 0,
  });
  useEffect(() => {
    if (!track.previewPlaying) return;
    const start = Date.now();
    const anchor = track.previewMs;
    const timer = setInterval(() => setTick({ anchor, elapsed: Date.now() - start }), 250);
    return () => clearInterval(timer);
  }, [track.previewPlaying, track.previewMs]);
  const elapsed = tick.anchor === track.previewMs ? tick.elapsed : 0;
  return track.previewPlaying ? Math.min(track.durationMs, track.previewMs + elapsed) : track.previewMs;
}

/**
 * Under a duel's card: its full-card-width scrub bar (tall touch area,
 * draggable thumb, floating time tooltip while scrubbing), then its circular
 * play/pause button centered between elapsed time and total duration — matching
 * the desktop duel player.
 */
function Preview({ track, width, send }: { track: RankedTrackDto; width: number; send: Send }) {
  const colors = useColors();
  const styles = useStyles();
  const liveMs = usePreviewMs(track);
  const duration = track.durationMs;
  const enabled = duration > 0;
  const playing = track.previewPlaying;

  const widthSv = useSharedValue(width);
  const draggingSv = useSharedValue(false);
  const dragRatioSv = useSharedValue(0);
  const baseRatioSv = useSharedValue(0);

  const [dragMs, setDragMs] = useState<number | null>(null);
  const [held, setHeld] = useState<{ ms: number; at: number } | null>(null);
  const settleTimer = useRef<ReturnType<typeof setTimeout> | null>(null);
  const latest = useRef({ duration, trackId: track.id, previewMs: track.previewMs, send });
  useLayoutEffect(() => {
    latest.current = { duration, trackId: track.id, previewMs: track.previewMs, send };
  });
  useLayoutEffect(() => {
    widthSv.set(width);
  }, [widthSv, width]);
  useEffect(
    () => () => {
      if (settleTimer.current != null) clearTimeout(settleTimer.current);
    },
    [],
  );

  const commitSeek = useCallback((ratio: number) => {
    const { duration: dur, trackId, previewMs, send: dispatch } = latest.current;
    if (dur <= 0) return;
    const target = Math.max(0, Math.min(dur, Math.round(ratio * dur)));
    if (settleTimer.current != null) clearTimeout(settleTimer.current);
    setHeld({ ms: target, at: previewMs });
    settleTimer.current = setTimeout(() => setHeld(null), SCRUB_SETTLE_MS);
    dispatch({ kind: "previewDuelTrack", track: trackId, at: target });
  }, []);

  const beginDrag = useCallback((ratio: number) => {
    void Haptics.selectionAsync().catch(() => {});
    setDragMs(Math.round(ratio * latest.current.duration));
  }, []);
  const moveDrag = useCallback((ratio: number) => {
    setDragMs(Math.round(ratio * latest.current.duration));
  }, []);
  const endDrag = useCallback(
    (canceled: boolean, ratio: number) => {
      setDragMs(null);
      if (!canceled) commitSeek(ratio);
    },
    [commitSeek],
  );
  const tapSeek = useCallback(
    (ratio: number) => {
      void Haptics.selectionAsync().catch(() => {});
      commitSeek(ratio);
    },
    [commitSeek],
  );

  const holding = held != null && held.at === track.previewMs;
  const shownMs = Math.max(
    0,
    Math.min(enabled ? duration : liveMs, dragMs ?? (holding ? held.ms : liveMs)),
  );
  const ratio = enabled ? shownMs / duration : 0;
  useLayoutEffect(() => {
    baseRatioSv.set(ratio);
  }, [baseRatioSv, ratio]);

  const pan = usePanGesture({
    enabled,
    activeOffsetX: [-3, 3],
    failOffsetY: [-18, 18],
    onActivate: (event) => {
      "worklet";
      const w = widthSv.get();
      if (w <= 0) return;
      const r = Math.max(0, Math.min(1, event.x / w));
      draggingSv.set(true);
      dragRatioSv.set(r);
      scheduleOnRN(beginDrag, r);
    },
    onUpdate: (event) => {
      "worklet";
      if (!draggingSv.get()) return;
      const w = widthSv.get();
      if (w <= 0) return;
      const r = Math.max(0, Math.min(1, event.x / w));
      dragRatioSv.set(r);
      scheduleOnRN(moveDrag, r);
    },
    onFinalize: (event) => {
      "worklet";
      if (!draggingSv.get()) return;
      draggingSv.set(false);
      scheduleOnRN(endDrag, event.canceled, dragRatioSv.get());
    },
  });
  const tap = useTapGesture({
    enabled,
    maxDistance: 10,
    onActivate: (event) => {
      "worklet";
      const w = widthSv.get();
      if (w <= 0) return;
      const r = Math.max(0, Math.min(1, event.x / w));
      scheduleOnRN(tapSeek, r);
    },
  });
  const gesture = useCompetingGestures(pan, tap);

  const fillStyle = useAnimatedStyle(() => {
    const r = draggingSv.get() ? dragRatioSv.get() : baseRatioSv.get();
    return { width: widthSv.get() * r };
  });
  const thumbStyle = useAnimatedStyle(() => {
    const active = draggingSv.get();
    const r = active ? dragRatioSv.get() : baseRatioSv.get();
    return {
      transform: [
        { translateX: widthSv.get() * r - SCRUB_THUMB / 2 },
        { scale: active ? 1.3 : 1 },
      ],
    };
  });
  const tipStyle = useAnimatedStyle(() => {
    const w = widthSv.get();
    const x = Math.max(0, Math.min(w - TIP_WIDTH, w * dragRatioSv.get() - TIP_WIDTH / 2));
    return { transform: [{ translateX: x }] };
  });

  const onAction = (event: AccessibilityActionEvent) => {
    if (!enabled) return;
    const step = SCRUB_STEP_MS / duration;
    if (event.nativeEvent.actionName === "increment") commitSeek(Math.min(1, ratio + step));
    if (event.nativeEvent.actionName === "decrement") commitSeek(Math.max(0, ratio - step));
  };

  return (
    <View style={styles.preview}>
      <View style={styles.scrubWrap}>
        {dragMs != null ? (
          <Animated.View pointerEvents="none" style={[styles.tip, tipStyle]}>
            <Text style={styles.tipText}>{formatTime(dragMs)}</Text>
          </Animated.View>
        ) : null}
        <GestureDetector gesture={gesture}>
          <View
            accessible
            accessibilityRole="adjustable"
            accessibilityLabel={`${track.title} preview`}
            accessibilityValue={{
              min: 0,
              max: 100,
              now: Math.round(ratio * 100),
              text: `${formatTime(shownMs)} of ${formatTime(duration)}`,
            }}
            accessibilityActions={[{ name: "increment" }, { name: "decrement" }]}
            onAccessibilityAction={onAction}
            accessibilityState={{ disabled: !enabled }}
            onLayout={(event) => widthSv.set(event.nativeEvent.layout.width)}
            style={styles.scrubTouch}
          >
            <View pointerEvents="none" style={styles.scrubTrack}>
              <Animated.View
                style={[styles.scrubFill, playing && styles.scrubFillPlaying, fillStyle]}
              />
            </View>
            {enabled && width > 0 ? (
              <Animated.View
                pointerEvents="none"
                style={[styles.scrubThumb, playing && styles.scrubThumbPlaying, thumbStyle]}
              />
            ) : null}
          </View>
        </GestureDetector>
      </View>
      <View style={styles.controls}>
        <Text style={[styles.time, playing && styles.timePlaying]}>{formatTime(shownMs)}</Text>
        <Pressable
          accessibilityRole="button"
          accessibilityLabel={playing ? `Pause ${track.title}` : `Listen to ${track.title}`}
          hitSlop={6}
          onPress={() => send({ kind: "previewDuelTrack", track: track.id, at: null })}
          style={({ pressed }) => [
            styles.playButton,
            playing && styles.playButtonPlaying,
            pressed && styles.pressed,
          ]}
        >
          <SharedIcon
            name={playing ? "pause" : "play"}
            size={14}
            color={playing ? colors.onAccent : colors.text}
          />
        </Pressable>
        <Text style={[styles.time, styles.timeEnd, playing && styles.timePlaying]}>
          {formatTime(duration)}
        </Text>
      </View>
    </View>
  );
}

/** A track of the ranking: its place, title, artist, duels and Elo rating. */
function RankedRow({ track, index }: { track: RankedTrackDto; index: number }) {
  const styles = useStyles();
  return (
    <View
      accessible
      accessibilityLabel={`${index + 1}. ${track.title}, ${track.artist}, rated ${track.rating ?? "none"}, ${plural(track.duels, "duel")}`}
      style={[styles.row, index > 0 && styles.rowLine]}
    >
      <Text style={styles.place}>{index + 1}</Text>
      <View style={styles.rowText}>
        <Text numberOfLines={1} style={styles.rowTitle}>{track.title}</Text>
        <Text numberOfLines={1} style={styles.small}>{track.artist}</Text>
      </View>
      <Text style={styles.rowDuels}>{plural(track.duels, "duel")}</Text>
      <Text style={styles.rowRating}>{track.rating ?? "–"}</Text>
    </View>
  );
}

const useStyles = makeStyles((colors) => ({
  screen: { flex: 1, backgroundColor: colors.background },
  topBar: { borderBottomColor: colors.line, borderBottomWidth: 1, paddingHorizontal: 10, paddingVertical: 8 },
  back: { alignSelf: "flex-start", alignItems: "center", flexDirection: "row", gap: 4, padding: 6 },
  backText: { color: colors.text, fontSize: 15, fontWeight: "600" },
  content: { gap: 14, padding: PADDING },
  title: { color: colors.text, fontSize: 28, fontWeight: "700" },
  duel: { alignItems: "center", gap: 16 },
  question: { alignItems: "center", gap: 2 },
  questionText: { color: colors.text, fontSize: 16, fontWeight: "600" },
  sides: { alignItems: "flex-start", flexDirection: "row", justifyContent: "space-between", width: "100%" },
  or: { alignItems: "center", justifyContent: "center", width: BETWEEN },
  orText: { color: colors.faint, fontSize: 13 },
  cover: { backgroundColor: colors.raised, borderRadius: 6 },
  coverPlaying: { borderColor: colors.accent, borderWidth: 2 },
  // Apart from the card above, so that a tap here never votes: matches desktop's
  // full-width bar over elapsed · play · duration.
  preview: { marginTop: 10, width: "100%" },
  scrubWrap: { position: "relative", width: "100%" },
  scrubTouch: { height: SCRUB_HEIGHT, justifyContent: "center" },
  scrubTrack: {
    backgroundColor: colors.raised,
    borderRadius: SCRUB_TRACK_HEIGHT / 2,
    height: SCRUB_TRACK_HEIGHT,
    overflow: "hidden",
  },
  scrubFill: { backgroundColor: colors.secondary, height: SCRUB_TRACK_HEIGHT },
  scrubFillPlaying: { backgroundColor: colors.accent },
  scrubThumb: {
    backgroundColor: colors.text,
    borderRadius: SCRUB_THUMB / 2,
    height: SCRUB_THUMB,
    left: 0,
    position: "absolute",
    width: SCRUB_THUMB,
  },
  scrubThumbPlaying: { backgroundColor: colors.accent },
  tip: {
    alignItems: "center",
    backgroundColor: colors.raised,
    borderRadius: 4,
    left: 0,
    paddingVertical: 2,
    position: "absolute",
    top: -18,
    width: TIP_WIDTH,
    zIndex: 1,
  },
  tipText: {
    color: colors.text,
    fontFamily: fonts.mono,
    fontSize: 11,
    fontVariant: ["tabular-nums"],
  },
  controls: { alignItems: "center", flexDirection: "row", marginTop: 4, width: "100%" },
  playButton: {
    alignItems: "center",
    backgroundColor: colors.surface,
    borderColor: colors.lineStrong,
    borderRadius: 17,
    borderWidth: 1,
    height: 34,
    justifyContent: "center",
    width: 34,
  },
  playButtonPlaying: { backgroundColor: colors.accent, borderColor: colors.accent },
  time: {
    color: colors.faint,
    flex: 1,
    fontFamily: fonts.mono,
    fontSize: 11,
    fontVariant: ["tabular-nums"],
  },
  timeEnd: { textAlign: "right" },
  timePlaying: { color: colors.muted },
  notHereWrap: { alignItems: "center", height: SCRUB_HEIGHT, justifyContent: "center", marginTop: 10 },
  titleRow: { alignItems: "center", flexDirection: "row", justifyContent: "space-between" },
  // A filter on the duels, as discreet as a listing's: a pill, filled when on.
  chip: {
    alignItems: "center",
    borderColor: colors.line,
    borderRadius: 14,
    borderWidth: 1,
    flexDirection: "row",
    gap: 4,
    paddingHorizontal: 10,
    paddingVertical: 4,
  },
  chipOn: { backgroundColor: colors.accent, borderColor: colors.accent },
  chipText: { color: colors.secondary, fontSize: 12 },
  chipTextOn: { color: colors.onAccent },
  caption: { alignItems: "center", gap: 1, paddingTop: 10 },
  sideTitle: { color: colors.text, fontSize: 14, fontWeight: "600" },
  sideArtist: { color: colors.secondary, fontSize: 13 },
  rating: { color: colors.faint, fontFamily: fonts.mono, fontSize: 11, fontVariant: ["tabular-nums"], marginTop: 2 },
  faint: { color: colors.faint, fontSize: 11 },
  draw: {
    alignItems: "center",
    backgroundColor: colors.surface,
    borderColor: colors.lineStrong,
    borderRadius: 8,
    borderWidth: 1,
    justifyContent: "center",
    minHeight: 36,
    paddingHorizontal: 16,
  },
  drawText: { color: colors.text, fontSize: 14, fontWeight: "600" },
  sectionHeader: { alignItems: "baseline", flexDirection: "row", justifyContent: "space-between", marginTop: 8 },
  section: { color: colors.muted, fontSize: 13, fontWeight: "600", letterSpacing: 0.4, textTransform: "uppercase" },
  card: {
    backgroundColor: colors.surface,
    borderColor: colors.line,
    borderRadius: 10,
    borderWidth: 1,
    paddingHorizontal: 12,
  },
  row: { alignItems: "center", flexDirection: "row", gap: 10, paddingVertical: 8 },
  rowLine: { borderTopColor: colors.line, borderTopWidth: 1 },
  place: { color: colors.faint, fontFamily: fonts.mono, fontSize: 12, fontVariant: ["tabular-nums"], width: 26 },
  rowText: { flex: 1, minWidth: 0 },
  rowTitle: { color: colors.text, fontSize: 14 },
  rowDuels: { color: colors.faint, fontFamily: fonts.mono, fontSize: 11, fontVariant: ["tabular-nums"] },
  rowRating: {
    color: colors.text,
    fontFamily: fonts.mono,
    fontSize: 13,
    fontVariant: ["tabular-nums"],
    textAlign: "right",
    width: 40,
  },
  small: { color: colors.muted, fontSize: 12 },
  muted: { color: colors.secondary, fontSize: 14 },
  error: { color: colors.error, fontSize: 14 },
  stale: { opacity: 0.5 },
  pressed: { opacity: 0.6 },
}));
