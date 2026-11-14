import SharedIcon from "./SharedIcon";
import React, { useEffect, useState } from "react";
import { Alert, Modal, Pressable, ScrollView, StyleSheet, Text, View } from "react-native";
import { useSafeAreaInsets } from "react-native-safe-area-context";
import Svg, { Circle, Path, Rect } from "react-native-svg";

import { tapeMobileClient, type Scope } from "@/src/tape/client";
import {
  cancelDownloads,
  collectionState,
  confirmRemoval,
  formatBytes,
  fraction,
  requestDownload,
  tracksText,
  unavailable,
} from "@/src/tape/downloads";
import type { CollectionFilesDto, DownloadPlanDto, RemovalPlanDto, TrackRowDto } from "@/src/tape/types";
import { errorMessage, useApp, useDevices, useDownloads, useReceived } from "@/src/tape/useAppSnapshot";

// The downloads' colors, as in the validated mock.
const BLUE = "#82AAFF";
const RED = "#EF8080";
const WARN = "#E8B35C";
const TEXT = "#F4F7F5";
const MUTED = "#8A95A8";
const DIM = "#566072";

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

export function Icon({ name, size = 14, color = TEXT }: { name: keyof typeof PATHS; size?: number; color?: string }) {
  return (
    <Svg width={size} height={size} viewBox="0 0 14 14" fill="none">
      <Path d={PATHS[name]} stroke={color} strokeWidth={1.5} strokeLinecap="round" strokeLinejoin="round" />
    </Svg>
  );
}

/** No device can provide the file now. */
function OffIcon({ size = 14 }: { size?: number }) {
  return (
    <Svg width={size} height={size} viewBox="0 0 14 14" fill="none">
      <Circle cx={7} cy={7} r={5} stroke={DIM} strokeWidth={1.5} />
      <Path d="M3.5 10.5l7-7" stroke={DIM} strokeWidth={1.5} strokeLinecap="round" />
    </Svg>
  );
}

/** Some of a collection's files are here. */
function HalfDisc({ size = 12, color = MUTED }: { size?: number; color?: string }) {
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
  color = BLUE,
  stop = false,
}: {
  size: number;
  share: number | null;
  color?: string;
  stop?: boolean;
}) {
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
  const received = useReceived(track.file === "downloading" ? track.blob : null);
  const devices = useDevices();
  switch (track.file) {
    case "local":
      return null;
    case "downloading":
      return <ProgressRing size={16} share={received} />;
    case "failed":
      return <SharedIcon name="warning" size={14} color={RED} />;
    case "missing":
      return <SharedIcon name="warning" size={14} color={WARN} />;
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
  if (files.tracks > 0 && files.local >= files.tracks) return <SharedIcon name="check" size={12} color={MUTED} />;
  if (files.local > 0) return <HalfDisc />;
  return null;
}

/**
 * A collection's round button and what it says: download what is missing
 * (its size shown first), a ring while downloading (a tap stops this
 * collection), ✓ when all is here (a tap offers removal).
 */
export function CollectionButton({ scope, name, files }: { scope: Scope; name: string; files: CollectionFilesDto }) {
  const state = collectionState(files);
  if (state.kind === "empty") return null;
  const remove = () => act(() => confirmRemoval(scope, name));
  let icon: React.ReactNode;
  let lines: [string, string];
  let onPress: () => void;
  let label: string;
  switch (state.kind) {
    case "partial":
      icon = <SharedIcon name="download" size={18} />;
      lines = [`${state.local} of ${state.tracks} on this phone`, `${state.toDownload} more · ${formatBytes(state.bytes)}`];
      onPress = () => act(() => requestDownload(scope));
      label = `Download ${tracksText(state.toDownload)}, ${formatBytes(state.bytes)}`;
      break;
    case "downloading":
      icon = <ProgressRing size={24} share={state.fraction} stop />;
      lines = [`Downloading ${tracksText(state.downloading)}`, `${state.local} of ${state.tracks} on this phone`];
      onPress = () => act(() => cancelDownloads(scope));
      label = "Stop downloading";
      break;
    case "allHere":
      icon = <SharedIcon name="check" size={18} />;
      lines = ["On this phone", formatBytes(state.bytes)];
      onPress = remove;
      label = "On this phone. Remove from this phone";
      break;
  }
  return (
    <View style={styles.collection}>
      <Pressable
        accessibilityRole="button"
        accessibilityLabel={label}
        onPress={onPress}
        onLongPress={files.local > 0 ? remove : undefined}
        style={({ pressed }) => [styles.round, state.kind === "downloading" && styles.roundOn, pressed && styles.pressed]}
      >
        {icon}
      </Pressable>
      <View>
        <Text style={styles.info}>{lines[0]}</Text>
        <Text style={styles.info}>{lines[1]}</Text>
      </View>
    </View>
  );
}

// --- Long-press actions ---------------------------------------------------

export type ActionsTarget = { scope: Scope; name: string };

/** What "Play next" and "Add to queue" take: a track, an album or one tag. */
function queueSource(scope: Scope): { kind: "track" | "album" | "tag"; id: string } | null {
  if (scope.kind === "track" || scope.kind === "album") return { kind: scope.kind, id: scope.id };
  if (scope.kind === "tags") {
    const ids = JSON.parse(scope.id) as string[];
    if (ids.length === 1) return { kind: "tag", id: ids[0] };
  }
  return null;
}

/**
 * Both verbs of a track, an album, an artist or a tag, with their sizes
 * from the plans: download what is missing, remove what is here.
 */
export function FileActions({ target, onClose }: { target: ActionsTarget | null; onClose: () => void }) {
  const insets = useSafeAreaInsets();
  const app = useApp();
  const queue = target == null ? null : queueSource(target.scope);
  // The plans of the target they were counted for.
  const [counted, setCounted] = useState<{
    target: ActionsTarget;
    plans?: { download: DownloadPlanDto; removal: RemovalPlanDto };
    error?: string;
  } | null>(null);
  useEffect(() => {
    if (target == null) return;
    let current = true;
    Promise.all([tapeMobileClient.planDownload(target.scope), tapeMobileClient.planRemoval(target.scope)]).then(
      ([download, removal]) => current && setCounted({ target, plans: { download, removal } }),
      (error) => current && setCounted({ target, error: errorMessage(error) }),
    );
    return () => {
      current = false;
    };
  }, [target]);
  const plans = counted?.target === target ? counted.plans : undefined;
  const failure = counted?.target === target ? counted.error : undefined;

  const choose = (action: () => Promise<unknown>) => {
    onClose();
    act(action);
  };
  return (
    <Modal animationType="slide" transparent visible={target != null} onRequestClose={onClose}>
      <Pressable style={styles.dim} onPress={onClose} />
      <View style={[styles.sheet, { paddingBottom: 16 + insets.bottom }]}>
        <View style={styles.grab} />
        <Text numberOfLines={1} style={styles.sheetTitle}>{target?.name}</Text>
        {failure != null ? (
          <Text style={[styles.muted, { color: RED }]}>{failure}</Text>
        ) : plans == null ? (
          <Text style={styles.muted}>Counting the files…</Text>
        ) : (
          <>
            {queue != null && (app?.tracklist.totalCount ?? 0) > 0 && plans.removal.tracks > 0 ? (
              <>
                <ActionRow icon={<SharedIcon name="download" size={14} />} text="Play next" onPress={() => choose(() => tapeMobileClient.queueSource(queue.kind, queue.id, true))} />
                <ActionRow icon={<SharedIcon name="download" size={14} />} text="Add to queue" onPress={() => choose(() => tapeMobileClient.queueSource(queue.kind, queue.id, false))} />
              </>
            ) : null}
            {plans.download.tracks > 0 && target != null ? (
              <ActionRow
                icon={<SharedIcon name="download" size={14} />}
                text={`Download ${tracksText(plans.download.tracks)}`}
                detail={formatBytes(plans.download.bytes)}
                onPress={() => choose(() => requestDownload(target.scope))}
              />
            ) : null}
            {plans.removal.tracks > 0 && target != null ? (
              <ActionRow
                icon={<Icon name="trash" color={RED} />}
                text="Remove from this phone"
                detail={formatBytes(plans.removal.bytes)}
                danger
                onPress={() => choose(() => confirmRemoval(target.scope, target.name))}
              />
            ) : null}
            {plans.download.tracks === 0 && plans.removal.tracks === 0 ? (
              <Text style={styles.muted}>Nothing to download or remove.</Text>
            ) : null}
          </>
        )}
      </View>
    </Modal>
  );
}

function ActionRow({
  icon,
  text,
  detail,
  danger = false,
  onPress,
}: {
  icon: React.ReactNode;
  text: string;
  detail?: string;
  danger?: boolean;
  onPress: () => void;
}) {
  return (
    <Pressable accessibilityRole="button" onPress={onPress} style={({ pressed }) => [styles.action, pressed && styles.pressed]}>
      {icon}
      <Text style={[styles.actionText, danger && { color: RED }]}>{text}</Text>
      {detail ? <Text style={[styles.muted, styles.detail]}>{detail}</Text> : null}
    </Pressable>
  );
}

// --- The top bars' button and the overview --------------------------------

/**
 * The downloads' button for a top bar, while there are some: the share
 * done, a red dot when some failed. Its place is kept when there are none,
 * so that nothing moves when it appears.
 */
export function DownloadsButton() {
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
  const downloads = useDownloads();
  const insets = useSafeAreaInsets();
  return (
    <Modal animationType="slide" transparent visible onRequestClose={onClose}>
      <Pressable style={styles.dim} onPress={onClose} />
      <View style={[styles.sheet, styles.tallSheet, { paddingBottom: 16 + insets.bottom }]}>
        <View style={styles.grab} />
        <View style={styles.sheetHeader}>
          <Text style={styles.sheetTitle}>Downloads</Text>
          {downloads.remaining > 0 ? (
            <Pressable accessibilityRole="button" hitSlop={8} onPress={() => act(() => tapeMobileClient.cancelAllDownloads())}>
              <Text style={styles.link}>Cancel all</Text>
            </Pressable>
          ) : null}
        </View>
        <ScrollView contentContainerStyle={styles.sheetList}>
          {downloads.paused ? <Text style={[styles.muted, { color: WARN }]}>{downloads.paused}</Text> : null}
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
                <SharedIcon name="close" size={14} color={MUTED} />
              </Pressable>
            </View>
          ))}
          {downloads.failures.map((file) => (
            <View key={file.blob} style={styles.fileRow}>
              <SharedIcon name="warning" size={14} color={RED} />
              <View style={styles.fileText}>
                <Text numberOfLines={1} style={styles.actionText}>{file.title}</Text>
                <Text numberOfLines={2} style={[styles.small, { color: RED }]}>{file.reason}</Text>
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
          <Text style={[styles.small, { color: DIM }]}>Downloads continue in the background.</Text>
        </ScrollView>
      </View>
    </Modal>
  );
}

const styles = StyleSheet.create({
  pressed: { opacity: 0.6 },
  collection: { flexDirection: "row", alignItems: "center", gap: 12 },
  round: {
    alignItems: "center",
    borderColor: "#3C4960",
    borderRadius: 20,
    borderWidth: 1.5,
    height: 40,
    justifyContent: "center",
    width: 40,
  },
  roundOn: { backgroundColor: "#33456A", borderColor: "#3F5683" },
  info: { color: MUTED, fontSize: 12 },
  dim: { flex: 1, backgroundColor: "rgba(0, 0, 0, 0.6)" },
  sheet: {
    backgroundColor: "#1C2330",
    borderTopLeftRadius: 16,
    borderTopRightRadius: 16,
    gap: 4,
    paddingHorizontal: 16,
    paddingTop: 8,
  },
  tallSheet: { maxHeight: "75%" },
  grab: { alignSelf: "center", backgroundColor: "#3A4558", borderRadius: 2, height: 4, marginBottom: 10, width: 34 },
  sheetHeader: { alignItems: "baseline", flexDirection: "row", justifyContent: "space-between" },
  sheetTitle: { color: TEXT, fontSize: 16, fontWeight: "700", marginBottom: 6 },
  sheetList: { gap: 8, paddingBottom: 8 },
  link: { color: BLUE, fontSize: 14 },
  muted: { color: MUTED, fontSize: 13 },
  detail: { marginLeft: "auto" },
  small: { color: MUTED, fontSize: 12 },
  action: {
    alignItems: "center",
    borderTopColor: "#262E3C",
    borderTopWidth: 1,
    flexDirection: "row",
    gap: 12,
    minHeight: 48,
  },
  actionText: { color: TEXT, fontSize: 15 },
  fileRow: {
    alignItems: "center",
    borderTopColor: "#262E3C",
    borderTopWidth: 1,
    flexDirection: "row",
    gap: 10,
    paddingTop: 8,
  },
  fileText: { flex: 1, gap: 3, minWidth: 0 },
  bar: { backgroundColor: "#33405A", borderRadius: 2, height: 3, overflow: "hidden" },
  barFill: { backgroundColor: BLUE, height: 3 },
  slot: { alignItems: "center", height: 36, justifyContent: "center", width: 36 },
  slotButton: { alignItems: "center", height: 36, justifyContent: "center", width: 36 },
  slotArrow: { position: "absolute" },
  dot: { backgroundColor: RED, borderRadius: 3, height: 6, position: "absolute", right: 3, top: 3, width: 6 },
});
