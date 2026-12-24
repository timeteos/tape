import { ReportButton, errorAlert } from "@/src/components/BugReport";
import { reported, useRemoteName, useTargetFiles } from "@/src/tape/useTarget";
import SharedIcon from "./SharedIcon";
import React, { useCallback, useEffect, useRef, useState, type ComponentRef } from "react";
import { Pressable, StyleSheet, View, type StyleProp, type TextStyle } from "react-native";
import Animated, {
  cancelAnimation,
  Easing,
  useAnimatedProps,
  useAnimatedStyle,
  useReducedMotion,
  useSharedValue,
  withRepeat,
  withTiming,
} from "react-native-reanimated";
import { Text } from "./Text";
import Svg, { Circle, Path, Rect } from "react-native-svg";
import { scheduleOnRN } from "react-native-worklets";

import { PopupMenu, type PopupAnchor } from "./PopupMenu";

import { filesScope, tapeMobileClient, type Scope } from "@/src/tape/client";
import {
  cancelDownloads,
  confirmRemoval,
  formatBytes,
  formatBytesOf,
  formatSpeed,
  fraction,
  requestDownload,
  tracksText,
  unavailable,
} from "@/src/tape/downloads";
import type { CollectionFilesDto, DownloadsDto, TrackRowDto } from "@/src/tape/types";
import { errorMessage, useDevices, useDownloads, useReceived } from "@/src/tape/useAppSnapshot";
import { fonts, makeStyles, useColors } from "./theme";

/** Runs a download action; a failure is shown. */
export function act(action: () => Promise<unknown>) {
  action().catch((error) => errorAlert("Tape", errorMessage(error)));
}

// Shared catalog icons; file-specific marks use a 14-unit grid.

const PATHS = {
  retry: "M11.5 7a4.5 4.5 0 1 1-1.3-3.2M11.5 2v2.5H9",
  trash: "M2.5 4h9M5.5 4V2.5h3V4M3.8 4l.6 7.5h5.2l.6-7.5",
  minus: "M4 7h6",
} as const;

export function Icon({ name, size = 14, color }: { name: keyof typeof PATHS; size?: number; color?: string }) {
  const colors = useColors();
  color ??= colors.text;
  return (
    <Svg width={size} height={size} viewBox="0 0 14 14" fill="none">
      <Path d={PATHS[name]} stroke={color} strokeWidth={1.5} strokeLinecap="round" strokeLinejoin="round" />
    </Svg>
  );
}

/** The file cannot be played: no device can provide it now, or the selected remote player lacks it. */
export function OffIcon({ size = 14 }: { size?: number }) {
  const colors = useColors();
  return (
    <Svg width={size} height={size} viewBox="0 0 14 14" fill="none">
      <Circle cx={7} cy={7} r={5} stroke={colors.faint} strokeWidth={1.5} />
      <Path d="M3.5 10.5l7-7" stroke={colors.faint} strokeWidth={1.5} strokeLinecap="round" />
    </Svg>
  );
}

/** Some of a collection's files are here. */
function HalfDisc({ size = 12, color }: { size?: number; color?: string }) {
  const colors = useColors();
  color ??= colors.muted;
  return (
    <Svg width={size} height={size} viewBox="0 0 14 14" fill="none">
      <Circle cx={7} cy={7} r={5} stroke={color} strokeWidth={1.5} />
      <Path d="M7 2a5 5 0 0 1 0 10z" fill={color} />
    </Svg>
  );
}

/**
 * An endless spinner matching the desktop's: a quarter arc turning over a faint
 * circle in 900ms, still under reduced motion.
 */
function Spinner({ size, color, stop = false }: { size: number; color: string; stop?: boolean }) {
  const reduced = useReducedMotion();
  const angle = useSharedValue(0);
  useEffect(() => {
    if (reduced) {
      cancelAnimation(angle);
      angle.set(0);
      return;
    }
    angle.set(0);
    angle.set(withRepeat(withTiming(360, { duration: 900, easing: Easing.linear }), -1, false));
    return () => cancelAnimation(angle);
  }, [angle, reduced]);
  const spin = useAnimatedStyle(() => ({
    transform: [{ rotate: `${angle.get()}deg` }],
  }));
  return (
    <View style={{ width: size, height: size, alignItems: "center", justifyContent: "center" }}>
      <Svg width={size} height={size} viewBox="0 0 14 14" fill="none" style={StyleSheet.absoluteFill}>
        <Circle cx={7} cy={7} r={5.5} stroke={color} strokeWidth={1.4} opacity={0.3} />
        {stop ? <Rect x={5.4} y={5.4} width={3.2} height={3.2} fill={color} /> : null}
      </Svg>
      <Animated.View style={[StyleSheet.absoluteFill, spin]}>
        <Svg width={size} height={size} viewBox="0 0 14 14" fill="none">
          <Path d="M7 1.5A5.5 5.5 0 0 1 12.5 7" stroke={color} strokeWidth={1.4} />
        </Svg>
      </Animated.View>
    </View>
  );
}

/**
 * A download's ring: the share done clockwise from the top over a faint
 * circle, or, for `null`, the animated spinner (requested, waiting to start).
 * `stop` adds the square that says a tap stops it.
 */
export function ProgressRing({
  size,
  share,
  color,
  stop = false,
}: {
  size: number;
  share: number | null;
  color?: string;
  stop?: boolean;
}) {
  const colors = useColors();
  color ??= colors.accent;
  if (share == null) {
    return <Spinner size={size} color={color} stop={stop} />;
  }
  const circumference = 2 * Math.PI * 5.5;
  return (
    <Svg width={size} height={size} viewBox="0 0 14 14" fill="none">
      <Circle cx={7} cy={7} r={5.5} stroke={color} strokeWidth={1.4} opacity={0.3} />
      <Circle
        cx={7}
        cy={7}
        r={5.5}
        stroke={color}
        strokeWidth={1.4}
        strokeDasharray={`${share * circumference} ${circumference}`}
        transform="rotate(-90 7 7)"
      />
      {stop ? <Rect x={5.4} y={5.4} width={3.2} height={3.2} fill={color} /> : null}
    </Svg>
  );
}

// --- A track's file -------------------------------------------------------

/** Static marks for scrolling rows, before the live transfer indicator takes over. */
export const fileMark = {
  local: "✓", remote: "↓", pending: "◷", downloading: "◌", failed: "!", missing: "!",
} as const;

/** The resting check of a file here, and the ring of one being downloaded. */
const CHECK_SIZE = 11;
const RING_SIZE = 16;

/** The shape of `assets/icons/check.svg`, on its 16-unit grid, to draw it. */
const CHECK_PATH = "M3.6 8.2L6.6 11.2L12.4 4.6";
const CHECK_LENGTH = Math.hypot(3, 3) + Math.hypot(5.8, 6.6);

const AnimatedPath = Animated.createAnimatedComponent(Path);

const NOT_COMPLETING: Completing = [false, () => {}];

/** How far `t` is from `from` to `to`, 0 to 1, eased out (cubic). */
function phase(t: number, from: number, to: number) {
  "worklet";
  return 1 - (1 - Math.min(1, Math.max(0, (t - from) / (to - from)))) ** 3;
}

/**
 * A download completing, in 650ms: the full ring fades and shrinks as a check
 * draws itself, which then takes the resting check's colour and size.
 */
function Completion({ onDone }: { onDone: () => void }) {
  const colors = useColors();
  const t = useSharedValue(0);
  useEffect(() => {
    t.set(
      withTiming(1, { duration: 650, easing: Easing.linear }, (finished) => {
        "worklet";
        if (finished) scheduleOnRN(onDone);
      }),
    );
    return () => cancelAnimation(t);
  }, [t, onDone]);
  const ring = useAnimatedStyle(() => {
    const gone = phase(t.get(), 0, 0.4);
    return { opacity: 1 - gone, transform: [{ scale: 1 - 0.3 * gone }] };
  });
  const check = useAnimatedStyle(() => ({
    transform: [{ scale: 1 - (1 - CHECK_SIZE / RING_SIZE) * phase(t.get(), 0.75, 1) }],
  }));
  const drawn = useAnimatedProps(() => ({
    strokeDashoffset: CHECK_LENGTH * (1 - phase(t.get(), 0.25, 0.7)),
  }));
  // The resting colour fades in over the accent.
  const resting = useAnimatedProps(() => ({ opacity: phase(t.get(), 0.75, 1) }));
  return (
    <View style={{ width: RING_SIZE, height: RING_SIZE }}>
      <Animated.View style={[StyleSheet.absoluteFill, ring]}>
        <ProgressRing size={RING_SIZE} share={1} />
      </Animated.View>
      <Animated.View style={[StyleSheet.absoluteFill, check]}>
        <Svg width={RING_SIZE} height={RING_SIZE} viewBox="0 0 16 16" fill="none">
          <AnimatedPath
            d={CHECK_PATH}
            stroke={colors.accent}
            strokeWidth={1.2}
            strokeDasharray={CHECK_LENGTH}
            animatedProps={drawn}
          />
          <AnimatedPath d={CHECK_PATH} stroke={colors.faint} strokeWidth={1.2} animatedProps={resting} />
        </Svg>
      </Animated.View>
    </View>
  );
}

/** Whether a row's file just came, and what ends its animation. */
export type Completing = readonly [boolean, () => void];

/**
 * Whether this row saw its file asked for or being downloaded and now sees it
 * here (a slow page may never show it downloading), until `settle`. A list's
 * cell that now shows another file starts over. Kept by the row, not the icon:
 * the swipe around a row remounts it when its file comes.
 */
export function useCompleting({ blob, file }: TrackRowDto): Completing {
  const [seen, setSeen] = useState({ blob, file, completing: false });
  if (seen.blob !== blob || seen.file !== file) {
    const completing =
      blob != null && seen.blob === blob && (seen.file === "downloading" || seen.file === "pending") && file === "local";
    setSeen({ blob, file, completing });
  }
  const settle = useCallback(() => setSeen((seen) => ({ ...seen, completing: false })), []);
  return [seen.completing, settle];
}

/**
 * Where a track's file is: a small check when here; to download; a spinner while
 * starting or waiting for its first byte, then a ring per byte, full until the
 * row says the file is here, which `completing` animates (not under reduced
 * motion); failed; missing; or no device can provide it. Only this icon renders
 * again as bytes arrive. With a remote player selected, only whether that
 * device has it: its screen, or the crossed circle.
 */
export const TrackFileIcon = React.memo(function TrackFileIcon({
  track,
  completing: [completing, settle] = NOT_COMPLETING,
}: {
  track: TrackRowDto;
  completing?: Completing;
}) {
  const colors = useColors();
  const transferring = track.file === "downloading" || track.file === "pending";
  const received = useReceived(transferring ? track.blob : null);
  const devices = useDevices();
  const reduced = useReducedMotion();
  const available = reported(useTargetFiles(), track.blob);
  if (available != null) return available ? <RemoteMark /> : <OffIcon />;
  switch (track.file) {
    case "local":
      if (completing && !reduced) return <Completion onDone={settle} />;
      // As on desktop, smaller and fainter than the icons that ask for a tap.
      return <SharedIcon name="check" size={CHECK_SIZE} color={colors.faint} />;
    case "pending":
      // Its first byte, or its end, may come before its row says it started.
      return <ProgressRing size={RING_SIZE} share={received} />;
    case "downloading":
      return <ProgressRing size={RING_SIZE} share={received} />;
    case "failed":
      return <SharedIcon name="warning" size={14} color={colors.error} />;
    case "missing":
      return <SharedIcon name="warning" size={14} color={colors.warning} />;
    case "remote":
      return unavailable(track, devices) ? <OffIcon /> : <SharedIcon name="download" size={14} />;
  }
});

/**
 * On the selected remote player: a screen in the accent colour, at the resting
 * check's size, where this device shows ✓; `partial`, its left half filled,
 * where it shows a half-disc.
 */
export function RemoteMark({ size = CHECK_SIZE, partial = false }: { size?: number; partial?: boolean }) {
  const colors = useColors();
  return <SharedIcon name={partial ? "monitorHalf" : "monitor"} size={size} color={colors.accent} />;
}

/** What a row's file says, for its accessibility label. */
export function fileLabel(track: TrackRowDto) {
  switch (track.file) {
    case "local":
      return "On this phone";
    case "pending":
      return "Starting download, tap to stop";
    case "downloading":
      return "Downloading, tap to stop";
    case "failed":
      return `Download failed: ${track.failure ?? ""}. Tap to retry`;
    case "missing":
      return "Gone from this phone, tap to download again";
    case "remote":
      return "Tap to download";
  }
}

// --- A collection ---------------------------------------------------------

/** Whether `scope`'s files are being removed from this phone. */
function useRemoving(scope: Scope | undefined) {
  const { removing } = useDownloads();
  return scope != null && removing != null && removing.kind === scope.kind && removing.id === scope.id;
}

/**
 * A small mark on an album, an artist or a tag: ✓ all here, half-disc some,
 * nothing when none; on a remote player, its screen, full or half filled.
 */
export function CollectionBadge({ files, album, artist, count, total }: {
  files: CollectionFilesDto; album?: string; artist?: string; count?: number; total?: number;
}) {
  const target = useTargetFiles();
  const here = count ?? (target == null ? files.local : album ? target.albums[album] : target.artists[artist ?? ""]) ?? 0;
  const colors = useColors();
  if (here === 0) return null;
  const all = here === (total ?? files.tracks);
  if (target != null) return <RemoteMark size={12} partial={!all} />;
  return all ? <SharedIcon name="check" size={12} color={colors.muted} /> : <HalfDisc />;
}

/** A pie: the share filled clockwise from the top, in a circle. */
function Pie({ share, size, color }: { share: number; size: number; color: string }) {
  const r = 5.5;
  const angle = Math.min(share, 1) * 2 * Math.PI;
  const x = 7 + r * Math.sin(angle);
  const y = 7 - r * Math.cos(angle);
  return (
    <Svg width={size} height={size} viewBox="0 0 14 14" fill="none">
      <Circle cx={7} cy={7} r={r} stroke={color} strokeWidth={1.3} />
      {share >= 1 ? (
        <Circle cx={7} cy={7} r={r} fill={color} />
      ) : share > 0 ? (
        <Path d={`M7 7V${7 - r}A${r} ${r} 0 ${angle > Math.PI ? 1 : 0} 1 ${x} ${y}Z`} fill={color} />
      ) : null}
    </Svg>
  );
}

/**
 * How much of a collection is on this phone: a pie, its tracks here of all
 * ("4/10") and their size of all ("120/300 MB"); a spinner instead of the pie
 * while `scope`'s files are being removed. It only tells: the collection's menu
 * downloads and removes.
 */
export function CollectionSummary({ files, scope }: { files: CollectionFilesDto; scope: Scope }) {
  const colors = useColors();
  const styles = useStyles();
  const removing = useRemoving(scope);
  if (files.tracks === 0) return null;
  const active = files.downloading > 0 || files.pending > 0;
  const share = files.downloading > 0 ? fraction(files.localBytes, files.bytes) : null;
  return (
    <View
      accessible
      accessibilityLabel={`${files.local} of ${tracksText(files.tracks)} on this phone, ${formatBytes(files.localBytes)}${removing ? ", removing" : active ? ", downloading" : ""}`}
      style={styles.summary}
    >
      {removing ? (
        <ProgressRing size={14} share={null} color={colors.secondary} />
      ) : active ? (
        <ProgressRing size={14} share={share} color={colors.accent} />
      ) : (
        <Pie share={files.local / files.tracks} size={14} color={colors.secondary} />
      )}
      <Text style={styles.summaryCount}>{`${files.local}/${files.tracks}`}</Text>
      <Text style={styles.summarySize}>{formatBytesOf(files.localBytes, files.bytes)}</Text>
    </View>
  );
}

/**
 * How much of a collection the selected remote player has: its screen (full,
 * half filled for some, unlit for none), then "4/10 on <its name>".
 */
export function RemoteSummary({ count, total, style }: { count: number; total: number; style: StyleProp<TextStyle> }) {
  const colors = useColors();
  const styles = useStyles();
  const name = useRemoteName();
  return (
    <View accessible accessibilityLabel={`${count} of ${tracksText(total)} on ${name ?? "the remote player"}`} style={styles.remoteSummary}>
      {count > 0 ? <RemoteMark size={12} partial={count < total} /> : <SharedIcon name="monitor" size={12} color={colors.muted} />}
      <Text style={style}>{`${count}/${total} on ${name ?? "Remote player"}`}</Text>
    </View>
  );
}

/**
 * A collection's round button and what it says: download what is missing
 * (its size shown first), a spinner/ring while starting or downloading (a tap
 * stops this collection), ✓ when all is here (a tap offers removal), a
 * spinner while its files are being removed.
 */
export function CollectionButton({ scope, name, files }: { scope: Scope; name: string; files: CollectionFilesDto }) {
  const styles = useStyles();
  const colors = useColors();
  const removing = useRemoving(scope);
  const { downloadState: state, local, tracks } = files;
  if (state.kind === "empty") return null;
  const remove = () => act(() => confirmRemoval(scope, name));
  let icon: React.ReactNode;
  let lines: [string, string];
  let onPress: () => void;
  let label: string;
  if (removing) {
    icon = <ProgressRing size={24} share={null} color={colors.secondary} />;
    lines = ["Removing from this phone", `${local} of ${tracks} on this phone`];
    onPress = () => {};
    label = "Removing from this phone";
  } else switch (state.kind) {
    case "partial":
      icon = <SharedIcon name="download" size={18} />;
      lines = [`${local} of ${tracks} on this phone`, `${state.missingTracks} more · ${formatBytes(state.missingBytes)}`];
      onPress = () => act(() => requestDownload(scope));
      label = `Download ${tracksText(state.missingTracks)}, ${formatBytes(state.missingBytes)}`;
      break;
    case "pending":
      icon = <ProgressRing size={24} share={null} stop />;
      lines = [`Starting ${tracksText(files.pending)}`, `${local} of ${tracks} on this phone`];
      onPress = () => act(() => cancelDownloads(scope));
      label = "Stop downloading";
      break;
    case "downloading":
      icon = <ProgressRing size={24} share={fraction(files.localBytes, files.bytes)} stop />;
      lines = [`Downloading ${tracksText(files.downloading + files.pending)}`, `${local} of ${tracks} on this phone`];
      onPress = () => act(() => cancelDownloads(scope));
      label = "Stop downloading";
      break;
    case "allHere":
      icon = <SharedIcon name="check" size={18} />;
      lines = ["On this phone", formatBytes(files.localBytes)];
      onPress = remove;
      label = "On this phone. Remove from this phone";
      break;
  }
  const active = state.kind === "downloading" || state.kind === "pending";
  return (
    <View pointerEvents="box-none" style={styles.collection}>
      <Pressable
        accessibilityRole="button"
        accessibilityLabel={label}
        onPress={onPress}
        onLongPress={files.local > 0 ? remove : undefined}
        style={({ pressed }) => [styles.round, active && styles.roundOn, pressed && styles.pressed]}
      >
        {icon}
      </Pressable>
      {/* The text takes no touch: on a page's heading a swipe on it scrolls. */}
      <View pointerEvents="none">
        <Text style={styles.info}>{lines[0]}</Text>
        <Text style={styles.info}>{lines[1]}</Text>
      </View>
    </View>
  );
}

// --- The top bars' button and the overview --------------------------------

/** The numbers the button and the overview share. */
function summarize(downloads: DownloadsDto) {
  const running = downloads.running.reduce((sum, file) => sum + file.received, 0);
  const totalBytes = downloads.doneBytes + downloads.remainingBytes;
  const transferredBytes = Math.min(totalBytes, downloads.doneBytes + running);
  const paused = downloads.paused != null;
  const starting = !paused && downloads.remaining > 0 && transferredBytes === 0;
  const coversTotal = downloads.coversDone + downloads.coversRemaining;
  return {
    paused,
    starting,
    totalBytes,
    transferredBytes,
    tracksProgress: fraction(transferredBytes, totalBytes),
    coversProgress: fraction(downloads.coversDone, coversTotal),
  };
}

/** Roughly how long `bytes` take at `bytesPerSecond`: "<1 min", "~4 min", "~1 h 20 min". */
export function timeLeft(bytes: number, bytesPerSecond: number) {
  const seconds = Math.floor(bytes / Math.max(1, bytesPerSecond));
  const minutes = Math.ceil(seconds / 60);
  if (seconds < 60) return "<1 min";
  if (minutes < 60) return `~${minutes} min`;
  const rest = minutes % 60;
  return rest === 0 ? `~${Math.floor(minutes / 60)} h` : `~${Math.floor(minutes / 60)} h ${rest} min`;
}

/**
 * The downloads' button for a top bar, while there are some: a spinner while
 * tracks start, then their share done (amber while paused), the covers' share
 * in a neutral tone when only covers download, and a red dot when some failed.
 * Its place is kept when there are none, so that nothing moves when it appears.
 * A tap opens the overview under it.
 */
export function DownloadsButton() {
  const colors = useColors();
  const styles = useStyles();
  const downloads = useDownloads();
  const button = useRef<ComponentRef<typeof Pressable>>(null);
  const [anchor, setAnchor] = useState<PopupAnchor | null>(null);
  const close = () => {
    setAnchor(null);
    // The failures it showed are seen.
    act(() => tapeMobileClient.clearDownloadFailures());
  };
  const open = () =>
    button.current?.measureInWindow((x, y, width, height) => setAnchor({ x: x + width / 2, y: y + height }));
  const summary = summarize(downloads);
  const ring =
    downloads.remaining > 0 ? (
      <ProgressRing
        size={26}
        share={summary.starting ? null : summary.tracksProgress}
        color={summary.paused ? colors.warning : colors.accent}
      />
    ) : downloads.coversRemaining > 0 ? (
      <ProgressRing size={26} share={summary.coversProgress} color={colors.faint} />
    ) : (
      <ProgressRing size={26} share={1} color={colors.faint} />
    );
  const label = [
    downloads.remaining > 0 ? `${tracksText(downloads.remaining)} left` : null,
    downloads.coversRemaining > 0 ? coversText(downloads.coversRemaining) : null,
    downloads.failures.length > 0 ? `${downloads.failures.length} failed` : null,
  ].filter(Boolean);
  return (
    <View style={styles.slot}>
      {downloads.active || anchor != null ? (
        <Pressable
          ref={button}
          accessibilityRole="button"
          accessibilityLabel={`Downloads${label.length > 0 ? `, ${label.join(", ")}` : ""}`}
          hitSlop={6}
          onPress={open}
          style={({ pressed }) => [styles.slotButton, pressed && styles.pressed]}
        >
          {ring}
          <View style={styles.slotArrow}>
            <SharedIcon name="download" size={11} />
          </View>
          {downloads.failures.length > 0 ? <View style={styles.dot} /> : null}
        </Pressable>
      ) : null}
      <PopupMenu anchor={anchor} align="right" onClose={close}>
        <DownloadsOverview onClose={close} />
      </PopupMenu>
    </View>
  );
}

function coversText(count: number) {
  return `${count} ${count === 1 ? "cover" : "covers"} left`;
}

/**
 * A bar for the tracks and one for the covers, each while some remain;
 * failures in one line; cancelling it all. Each track's row shows its own file.
 */
function DownloadsOverview({ onClose }: { onClose: () => void }) {
  const colors = useColors();
  const styles = useStyles();
  const downloads = useDownloads();
  const summary = summarize(downloads);
  const anyLeft = downloads.remaining > 0 || downloads.coversRemaining > 0;
  const nothing = !anyLeft && downloads.failures.length === 0;
  const speed = downloads.bytesPerSecond;
  const left =
    summary.paused || speed == null
      ? `${downloads.remaining} left`
      : timeLeft(summary.totalBytes - summary.transferredBytes, speed);
  const latest = downloads.failures.at(-1);

  return (
    <View style={styles.overview}>
      <View style={styles.overviewHeader}>
        <Text style={styles.overviewTitle}>Downloads</Text>
        {summary.paused ? (
          <Text style={[styles.status, { color: colors.warning }]}>Paused</Text>
        ) : speed != null ? (
          <Text style={styles.speed}>{formatSpeed(speed)}</Text>
        ) : summary.starting ? (
          <View style={styles.starting}>
            <ProgressRing size={12} share={null} />
            <Text style={styles.status}>Starting</Text>
          </View>
        ) : null}
      </View>

      {nothing ? (
        <View style={styles.nothing}>
          <SharedIcon name="check" size={14} color={colors.muted} />
          <Text style={styles.muted}>Nothing left to download</Text>
        </View>
      ) : null}

      {downloads.remaining > 0 ? (
        <View style={styles.section}>
          <CountLine label="Tracks" done={downloads.done} total={downloads.done + downloads.remaining} />
          <View style={styles.bar}>
            <View
              style={[
                styles.barFill,
                {
                  width: `${summary.tracksProgress * 100}%`,
                  backgroundColor: summary.paused ? colors.warning : colors.accent,
                },
              ]}
            />
          </View>
          <View style={styles.meta}>
            <Text style={styles.monoSmall}>
              {`${formatBytes(summary.transferredBytes)} of ${formatBytes(summary.totalBytes)}`}
            </Text>
            <Text style={styles.monoSmall}>{left}</Text>
          </View>
        </View>
      ) : null}

      {downloads.paused ? (
        <View style={styles.notice}>
          <Text style={styles.noticeText}>{downloads.paused}</Text>
        </View>
      ) : null}

      {downloads.coversRemaining > 0 ? (
        <View style={styles.section}>
          <CountLine
            label="Covers"
            dim
            done={downloads.coversDone}
            total={downloads.coversDone + downloads.coversRemaining}
          />
          <View style={[styles.bar, styles.coverBar]}>
            <View
              style={[styles.barFill, { width: `${summary.coversProgress * 100}%`, backgroundColor: colors.faint }]}
            />
          </View>
        </View>
      ) : null}

      {latest != null ? (
        <View>
          <View style={styles.failRow}>
            <SharedIcon name="circleAlert" size={15} color={colors.error} />
            <Text numberOfLines={1} style={styles.failText}>
              {`${tracksText(downloads.failures.length)} failed`}
            </Text>
            <Pressable
              accessibilityRole="button"
              accessibilityLabel="Retry the failed downloads"
              hitSlop={8}
              onPress={() => {
                const blobs = downloads.failures.map((file) => file.blob);
                onClose();
                act(() => requestDownload(filesScope(blobs)));
              }}
            >
              <Text style={styles.link}>Retry</Text>
            </Pressable>
            <Pressable
              accessibilityRole="button"
              accessibilityLabel="Dismiss the failures"
              hitSlop={8}
              onPress={() => act(() => tapeMobileClient.clearDownloadFailures())}
            >
              <Text style={styles.quietLink}>Dismiss</Text>
            </Pressable>
          </View>
          <Text numberOfLines={2} style={styles.failReason}>
            {latest.reason}
          </Text>
          <ReportButton title="Download failed" detail={latest.reason} />
        </View>
      ) : null}

      {downloads.warning ? (
        <View style={styles.notice}>
          <Text style={styles.noticeText}>{downloads.warning}</Text>
        </View>
      ) : null}

      {downloads.message ? <Text style={styles.muted}>{downloads.message}</Text> : null}

      {anyLeft ? (
        <View style={styles.footer}>
          <Text style={styles.footnote}>Continues in the background</Text>
          <Pressable
            accessibilityRole="button"
            accessibilityLabel="Cancel all downloads"
            hitSlop={8}
            onPress={() => act(() => tapeMobileClient.cancelAllDownloads())}
          >
            <Text style={styles.link}>Cancel all</Text>
          </Pressable>
        </View>
      ) : null}
    </View>
  );
}

/** "Tracks        12 of 34". */
function CountLine({ label, done, total, dim = false }: { label: string; done: number; total: number; dim?: boolean }) {
  const styles = useStyles();
  return (
    <View style={styles.countLine}>
      <Text style={[styles.countLabel, dim && styles.countLabelDim]}>{label}</Text>
      <Text style={styles.count}>
        {`${done} `}
        <Text style={styles.countOf}>{`of ${total}`}</Text>
      </Text>
    </View>
  );
}

const useStyles = makeStyles((colors) => ({
  pressed: { opacity: 0.6 },
  collection: { flexDirection: "row", alignItems: "center", gap: 12 },
  round: {
    alignItems: "center",
    borderColor: colors.lineStrong,
    borderRadius: 20,
    borderWidth: 1.5,
    height: 40,
    justifyContent: "center",
    width: 40,
  },
  roundOn: { backgroundColor: colors.active, borderColor: colors.lineStrong },
  info: { color: colors.muted, fontSize: 12 },
  summary: { alignItems: "center", flexDirection: "row", gap: 8 },
  // Told, never touched: over a list, a swipe on it scrolls the list.
  remoteSummary: { alignItems: "center", flexDirection: "row", gap: 6, pointerEvents: "none" },
  summaryCount: { color: colors.text, fontFamily: fonts.mono, fontSize: 13 },
  summarySize: { color: colors.muted, fontFamily: fonts.mono, fontSize: 13 },
  overview: { gap: 14, paddingBottom: 6, paddingHorizontal: 16, paddingTop: 8 },
  overviewHeader: { alignItems: "baseline", flexDirection: "row", justifyContent: "space-between" },
  overviewTitle: { color: colors.text, fontSize: 16, fontWeight: "600" },
  status: { color: colors.muted, fontSize: 13 },
  speed: { color: colors.secondary, fontFamily: fonts.mono, fontSize: 12 },
  starting: { alignItems: "center", flexDirection: "row", gap: 6 },
  nothing: { alignItems: "center", flexDirection: "row", gap: 8 },
  section: { gap: 6 },
  countLine: { alignItems: "baseline", flexDirection: "row", justifyContent: "space-between" },
  countLabel: { color: colors.text, fontSize: 15 },
  countLabelDim: { color: colors.muted },
  count: { color: colors.text, fontFamily: fonts.mono, fontSize: 13 },
  countOf: { color: colors.faint, fontFamily: fonts.mono, fontSize: 13 },
  bar: { backgroundColor: colors.line, borderRadius: 2, height: 4, overflow: "hidden" },
  coverBar: { height: 3 },
  barFill: { borderRadius: 2, height: "100%" },
  meta: { flexDirection: "row", justifyContent: "space-between" },
  notice: { backgroundColor: colors.warningSurface, borderRadius: 6, paddingHorizontal: 10, paddingVertical: 8 },
  noticeText: { color: colors.warning, fontSize: 13 },
  failRow: { alignItems: "center", flexDirection: "row", gap: 8 },
  failText: { color: colors.error, flex: 1, fontSize: 15 },
  failReason: { color: colors.muted, fontSize: 12, marginTop: 2, paddingLeft: 23 },
  footer: {
    alignItems: "center",
    borderTopColor: colors.line,
    borderTopWidth: StyleSheet.hairlineWidth,
    flexDirection: "row",
    justifyContent: "space-between",
    paddingTop: 10,
  },
  footnote: { color: colors.faint, fontSize: 12 },
  link: { color: colors.accent, fontSize: 15, paddingVertical: 4 },
  quietLink: { color: colors.muted, fontSize: 15, paddingVertical: 4 },
  muted: { color: colors.muted, fontSize: 13 },
  monoSmall: { color: colors.faint, fontFamily: fonts.mono, fontSize: 12 },
  slot: { alignItems: "center", height: 36, justifyContent: "center", width: 36 },
  slotButton: { alignItems: "center", height: 36, justifyContent: "center", width: 36 },
  slotArrow: { position: "absolute" },
  dot: { backgroundColor: colors.error, borderRadius: 3, height: 6, position: "absolute", right: 3, top: 3, width: 6 },
}));
