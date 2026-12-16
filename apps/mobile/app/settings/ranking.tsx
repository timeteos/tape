import { useEffect, useState } from "react";
import { useRouter } from "expo-router";
import { ActivityIndicator, Pressable, ScrollView, useWindowDimensions, View } from "react-native";
import { Image } from "expo-image";
import { useSafeAreaInsets } from "react-native-safe-area-context";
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
 * preview when it is on this phone.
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
        <Preview key={`${track.previewMs}:${track.previewPlaying}`} track={track} send={send} />
      ) : (
        <Text style={[styles.faint, styles.notHere]}>Not on this phone</Text>
      )}
    </View>
  );
}

/**
 * Where a duel track's preview is, moving while it plays. Counted from the
 * position received: its `Preview` is made again with each one.
 */
function usePreviewMs(track: RankedTrackDto) {
  const [elapsed, setElapsed] = useState(0);
  useEffect(() => {
    if (!track.previewPlaying) return;
    const start = Date.now();
    const timer = setInterval(() => setElapsed(Date.now() - start), 250);
    return () => clearInterval(timer);
  }, [track.previewPlaying]);
  return track.previewPlaying ? Math.min(track.durationMs, track.previewMs + elapsed) : track.previewMs;
}

/**
 * A duel track's preview: play or pause, then how far it is, a tap on the
 * bar playing it from there.
 */
function Preview({ track, send }: { track: RankedTrackDto; send: Send }) {
  const styles = useStyles();
  const colors = useColors();
  const [width, setWidth] = useState(0);
  const ms = usePreviewMs(track);
  const ratio = track.durationMs > 0 ? ms / track.durationMs : 0;
  const playing = track.previewPlaying;
  return (
    <View style={styles.preview}>
      <Pressable
        accessibilityRole="button"
        accessibilityLabel={playing ? `Pause ${track.title}` : `Listen to ${track.title}`}
        hitSlop={4}
        onPress={() => send({ kind: "previewDuelTrack", track: track.id, at: null })}
        style={({ pressed }) => [styles.playButton, pressed && styles.pressed]}
      >
        <SharedIcon name={playing ? "pause" : "play"} size={16} color={colors.onAccent} />
      </Pressable>
      <View style={styles.progress}>
        <Pressable
          accessibilityRole="adjustable"
          accessibilityLabel={`${track.title} preview`}
          accessibilityValue={{ text: `${formatTime(ms)} of ${formatTime(track.durationMs)}` }}
          onLayout={(event) => setWidth(event.nativeEvent.layout.width)}
          onPress={(event) => {
            if (width <= 0 || track.durationMs <= 0) return;
            const at = Math.round(Math.min(Math.max(event.nativeEvent.locationX / width, 0), 1) * track.durationMs);
            send({ kind: "previewDuelTrack", track: track.id, at });
          }}
          hitSlop={{ top: 10, bottom: 10 }}
          style={styles.bar}
        >
          <View style={[styles.barFill, playing && styles.barPlaying, { width: `${ratio * 100}%` }]} />
        </Pressable>
        <View style={styles.times}>
          <Text style={styles.time}>{formatTime(ms)}</Text>
          <Text style={styles.time}>{formatTime(track.durationMs)}</Text>
        </View>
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
  playButton: {
    alignItems: "center",
    backgroundColor: colors.accent,
    borderRadius: 18,
    height: 36,
    justifyContent: "center",
    width: 36,
  },
  // Apart from the card above, so that a tap here never votes.
  preview: { alignItems: "center", flexDirection: "row", gap: 10, marginTop: 14 },
  progress: { flex: 1, gap: 4, paddingTop: 12 },
  bar: { backgroundColor: colors.raised, borderRadius: 2, height: 4, overflow: "hidden" },
  barFill: { backgroundColor: colors.secondary, height: 4 },
  barPlaying: { backgroundColor: colors.accent },
  times: { flexDirection: "row", justifyContent: "space-between" },
  time: { color: colors.faint, fontFamily: fonts.mono, fontSize: 10, fontVariant: ["tabular-nums"] },
  notHere: { marginTop: 14, textAlign: "center" },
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
