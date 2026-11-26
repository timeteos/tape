import SharedIcon from "./SharedIcon";
import React, { useState } from "react";
import { Alert, Pressable, ScrollView, View } from "react-native";
import { Text } from "./Text";
import Svg, { Circle, Path, Rect } from "react-native-svg";

import { SheetFrame, SheetTitle } from "./Sheet";

import { tapeMobileClient, type Scope } from "@/src/tape/client";
import {
  cancelDownloads,
  confirmRemoval,
  formatBytes,
  fraction,
  requestDownload,
  tracksText,
  unavailable,
} from "@/src/tape/downloads";
import type { CollectionFilesDto, TrackRowDto } from "@/src/tape/types";
import { errorMessage, useDevices, useDownloads, useReceived } from "@/src/tape/useAppSnapshot";
import { fonts, makeStyles, useColors } from "./theme";

/** Runs a download action; a failure is shown. */
export function act(action: () => Promise<unknown>) {
  action().catch((error) => Alert.alert("Tape", errorMessage(error)));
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

/** No device can provide the file now. */
function OffIcon({ size = 14 }: { size?: number }) {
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
 * A download's ring: the share done clockwise from the top over a faint
 * circle, or, for `null`, a dashed circle (asked for, not started). `stop`
 * adds the square that says a tap stops it.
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
  const circumference = 2 * Math.PI * 5.5;
  return (
    <Svg width={size} height={size} viewBox="0 0 14 14" fill="none">
      {share == null ? (
        <Circle cx={7} cy={7} r={5.5} stroke={color} strokeWidth={1.4} strokeDasharray="1.6 2.3" />
      ) : (
        <>
          <Circle cx={7} cy={7} r={5.5} stroke={color} strokeWidth={1.4} opacity={0.25} />
          <Circle
            cx={7}
            cy={7}
            r={5.5}
            stroke={color}
            strokeWidth={1.4}
            strokeDasharray={`${share * circumference} ${circumference}`}
            transform="rotate(-90 7 7)"
          />
        </>
      )}
      {stop ? <Rect x={5.4} y={5.4} width={3.2} height={3.2} fill={color} /> : null}
    </Svg>
  );
}

// --- A track's file -------------------------------------------------------

/**
 * Where a track's file is: nothing when here; to download; a dashed circle
 * while it waits, then a ring per byte; failed; missing; or no device can
 * provide it. Only this icon renders again as bytes arrive.
 */
export const TrackFileIcon = React.memo(function TrackFileIcon({ track }: { track: TrackRowDto }) {
  const colors = useColors();
  const received = useReceived(track.file === "downloading" ? track.blob : null);
  const devices = useDevices();
  switch (track.file) {
    case "local":
      return null;
    case "downloading":
      return <ProgressRing size={16} share={received} />;
    case "failed":
      return <SharedIcon name="warning" size={14} color={colors.error} />;
    case "missing":
      return <SharedIcon name="warning" size={14} color={colors.warning} />;
    case "remote":
      return unavailable(track, devices) ? <OffIcon /> : <SharedIcon name="download" size={14} />;
  }
});

/** What a row's file says, for its accessibility label. */
export function fileLabel(track: TrackRowDto) {
  switch (track.file) {
    case "local":
      return "On this phone";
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

/** A small mark on an album: ✓ all here, half-disc some, nothing when none. */
export function CollectionBadge({ files }: { files: CollectionFilesDto }) {
  const colors = useColors();
  if (files.allHere) return <SharedIcon name="check" size={12} color={colors.muted} />;
  if (files.local > 0) return <HalfDisc />;
  return null;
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
 * ("4/10") and what they take. It only tells: the collection's menu
 * downloads and removes.
 */
export function CollectionSummary({ files }: { files: CollectionFilesDto }) {
  const colors = useColors();
  const styles = useStyles();
  if (files.tracks === 0) return null;
  const downloading = files.downloading > 0;
  return (
    <View
      accessible
      accessibilityLabel={`${files.local} of ${tracksText(files.tracks)} on this phone, ${formatBytes(files.localBytes)}${downloading ? ", downloading" : ""}`}
      style={styles.summary}
    >
      <Pie share={files.local / files.tracks} size={14} color={downloading ? colors.accent : colors.secondary} />
      <Text style={styles.summaryCount}>{`${files.local}/${files.tracks}`}</Text>
      <Text style={styles.summarySize}>{formatBytes(files.localBytes)}</Text>
    </View>
  );
}

/**
 * A collection's round button and what it says: download what is missing
 * (its size shown first), a ring while downloading (a tap stops this
 * collection), ✓ when all is here (a tap offers removal).
 */
export function CollectionButton({ scope, name, files }: { scope: Scope; name: string; files: CollectionFilesDto }) {
  const styles = useStyles();
  const { downloadState: state, local, tracks } = files;
  if (state.kind === "empty") return null;
  const remove = () => act(() => confirmRemoval(scope, name));
  let icon: React.ReactNode;
  let lines: [string, string];
  let onPress: () => void;
  let label: string;
  switch (state.kind) {
    case "partial":
      icon = <SharedIcon name="download" size={18} />;
      lines = [`${local} of ${tracks} on this phone`, `${state.missingTracks} more · ${formatBytes(state.missingBytes)}`];
      onPress = () => act(() => requestDownload(scope));
      label = `Download ${tracksText(state.missingTracks)}, ${formatBytes(state.missingBytes)}`;
      break;
    case "downloading":
      icon = <ProgressRing size={24} share={fraction(files.localBytes, files.bytes)} stop />;
      lines = [`Downloading ${tracksText(files.downloading)}`, `${local} of ${tracks} on this phone`];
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
  return (
    <View pointerEvents="box-none" style={styles.collection}>
      <Pressable
        accessibilityRole="button"
        accessibilityLabel={label}
        onPress={onPress}
        onLongPress={files.local > 0 ? remove : undefined}
        style={({ pressed }) => [styles.round, state.kind === "downloading" && styles.roundOn, pressed && styles.pressed]}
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

/**
 * The downloads' button for a top bar, while there are some: the share
 * done, a red dot when some failed. Its place is kept when there are none,
 * so that nothing moves when it appears.
 */
export function DownloadsButton() {
  const styles = useStyles();
  const downloads = useDownloads();
  const [open, setOpen] = useState(false);
  const close = () => {
    setOpen(false);
    // The failures it showed are seen.
    act(() => tapeMobileClient.clearDownloadFailures());
  };
  const done = fraction(downloads.doneBytes, downloads.doneBytes + downloads.remainingBytes);
  return (
    <View style={styles.slot}>
      {downloads.active ? (
        <Pressable
          accessibilityRole="button"
          accessibilityLabel={`Downloads, ${downloads.remaining} files left`}
          hitSlop={6}
          onPress={() => setOpen(true)}
          style={({ pressed }) => [styles.slotButton, pressed && styles.pressed]}
        >
          <ProgressRing size={26} share={done} />
          <View style={styles.slotArrow}>
            <SharedIcon name="download" size={11} />
          </View>
          {downloads.failures.length > 0 ? <View style={styles.dot} /> : null}
        </Pressable>
      ) : null}
      {open ? <DownloadsSheet onClose={close} /> : null}
    </View>
  );
}

/** What remains, the files running and those that failed. */
function DownloadsSheet({ onClose }: { onClose: () => void }) {
  const colors = useColors();
  const styles = useStyles();
  const downloads = useDownloads();
  return (
    <SheetFrame ownScroll onClose={onClose}>
      <View style={styles.sheetHeader}>
        <SheetTitle>Downloads</SheetTitle>
        {downloads.remaining > 0 ? (
          <Pressable accessibilityRole="button" accessibilityLabel="Cancel all downloads" hitSlop={8} onPress={() => act(() => tapeMobileClient.cancelAllDownloads())}>
            <Text style={styles.link}>Cancel all</Text>
          </Pressable>
        ) : null}
      </View>
      <ScrollView keyboardShouldPersistTaps="handled" contentContainerStyle={styles.sheetList}>
        {downloads.paused ? <Text style={[styles.muted, { color: colors.warning }]}>{downloads.paused}</Text> : null}
        <Text style={styles.muted}>
          {downloads.remaining === 0
            ? "Nothing left to download"
            : `${downloads.remaining} files left · ${formatBytes(downloads.remainingBytes)}`}
        </Text>
        {downloads.message ? <Text style={styles.muted}>{downloads.message}</Text> : null}
        {downloads.running.map((file) => (
          <View key={file.blob} style={styles.fileRow}>
            <View style={styles.fileText}>
              <Text numberOfLines={1} style={styles.actionText}>{file.title}</Text>
              <Text style={styles.small}>{`${formatBytes(file.received)} of ${formatBytes(file.size)}`}</Text>
              <View style={styles.bar}>
                <View style={[styles.barFill, { width: `${fraction(file.received, file.size) * 100}%` }]} />
              </View>
            </View>
            <Pressable
              accessibilityRole="button"
              accessibilityLabel={`Stop downloading ${file.title}`}
              hitSlop={10}
              onPress={() => act(() => cancelDownloads({ kind: "file", id: file.blob }))}
            >
              <SharedIcon name="close" size={14} color={colors.muted} />
            </Pressable>
          </View>
        ))}
        {downloads.failures.map((file) => (
          <View key={file.blob} style={styles.fileRow}>
            <SharedIcon name="warning" size={14} color={colors.error} />
            <View style={styles.fileText}>
              <Text numberOfLines={1} style={styles.actionText}>{file.title}</Text>
              <Text numberOfLines={2} style={[styles.small, { color: colors.error }]}>{file.reason}</Text>
            </View>
            <Pressable
              accessibilityRole="button"
              accessibilityLabel={`Retry ${file.title}`}
              hitSlop={10}
              onPress={() => act(() => requestDownload({ kind: "file", id: file.blob }))}
            >
              <Icon name="retry" />
            </Pressable>
          </View>
        ))}
        <Text style={[styles.small, { color: colors.faint }]}>Downloads continue in the background.</Text>
      </ScrollView>
    </SheetFrame>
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
  summaryCount: { color: colors.text, fontFamily: fonts.mono, fontSize: 13 },
  summarySize: { color: colors.muted, fontFamily: fonts.mono, fontSize: 13 },
  sheetHeader: { alignItems: "baseline", flexDirection: "row", justifyContent: "space-between" },
  sheetList: { gap: 8, paddingBottom: 8 },
  link: { color: colors.accent, fontSize: 14 },
  muted: { color: colors.muted, fontSize: 13 },
  small: { color: colors.muted, fontSize: 12 },
  actionText: { color: colors.text, fontSize: 15 },
  fileRow: {
    alignItems: "center",
    borderTopColor: colors.line,
    borderTopWidth: 1,
    flexDirection: "row",
    gap: 10,
    paddingTop: 8,
  },
  fileText: { flex: 1, gap: 3, minWidth: 0 },
  bar: { backgroundColor: colors.line, borderRadius: 2, height: 3, overflow: "hidden" },
  barFill: { backgroundColor: colors.accent, height: 3 },
  slot: { alignItems: "center", height: 36, justifyContent: "center", width: 36 },
  slotButton: { alignItems: "center", height: 36, justifyContent: "center", width: 36 },
  slotArrow: { position: "absolute" },
  dot: { backgroundColor: colors.error, borderRadius: 3, height: 6, position: "absolute", right: 3, top: 3, width: 6 },
}));
