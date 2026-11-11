import { Alert } from "react-native";
import { router } from "expo-router";

import { tapeMobileClient, type Scope } from "./client";
import type { CollectionFilesDto, DeviceDto, DownloadPlanDto, RemovalPlanDto, TrackRowDto } from "./types";
import { currentApp } from "./useAppSnapshot";

/** "46.0 MB", "1.4 GB", as on desktop. */
export function formatBytes(bytes: number): string {
  const units = ["B", "KB", "MB", "GB", "TB"];
  // One decimal under 100 (none for bytes), rounded before choosing the unit.
  const shown = (value: number, unit: number) =>
    unit === 0 || value >= 99.95 ? Math.round(value) : Math.round(value * 10) / 10;
  let value = bytes;
  let unit = 0;
  while (unit < units.length - 1 && shown(value, unit) >= 1000) {
    value /= 1000;
    unit += 1;
  }
  value = shown(value, unit);
  return unit === 0 || value >= 100
    ? `${value.toFixed(0)} ${units[unit]}`
    : `${value.toFixed(1)} ${units[unit]}`;
}

export function tracksText(count: number) {
  return count === 1 ? "1 track" : `${count} tracks`;
}

/** The share done, 0 to 1. */
export function fraction(done: number, total: number) {
  return total > 0 ? Math.min(1, Math.max(0, done / total)) : 0;
}

/** Where a collection's files stand, for its button and its badge. */
export type CollectionState =
  | { kind: "empty" }
  | { kind: "partial"; local: number; tracks: number; toDownload: number; bytes: number }
  | { kind: "downloading"; downloading: number; local: number; tracks: number; fraction: number }
  | { kind: "allHere"; bytes: number };

export function collectionState(files: CollectionFilesDto): CollectionState {
  if (files.tracks === 0) return { kind: "empty" };
  if (files.downloading > 0) {
    return {
      kind: "downloading",
      downloading: files.downloading,
      local: files.local,
      tracks: files.tracks,
      // Moves once per file that arrives.
      fraction: fraction(files.localBytes, files.bytes),
    };
  }
  if (files.local >= files.tracks) return { kind: "allHere", bytes: files.localBytes };
  return {
    kind: "partial",
    local: files.local,
    tracks: files.tracks,
    toDownload: files.tracks - files.local,
    bytes: Math.max(0, files.bytes - files.localBytes),
  };
}

/** Whether a download fits in the free space (unknown: it may). */
export function fits(plan: DownloadPlanDto) {
  return plan.freeBytes == null || plan.bytes <= plan.freeBytes;
}

/**
 * Downloads `scope`, or, when it does not fit in the free space, says so
 * and offers the storage screen.
 */
export async function requestDownload(scope: Scope) {
  // A plan that cannot be read: the command says why.
  const plan = await tapeMobileClient.planDownload(scope).catch(() => null);
  if (plan != null && !fits(plan)) {
    Alert.alert(
      "Not enough space",
      `${formatBytes(plan.bytes)} to download (${tracksText(plan.tracks)}), ` +
        `${formatBytes(plan.freeBytes ?? 0)} free on this phone.`,
      [
        { text: "Manage storage", onPress: () => router.push("/storage") },
        { text: "OK", style: "cancel" },
      ],
    );
    return;
  }
  await tapeMobileClient.download(scope.kind, scope.id);
}

export function cancelDownloads(scope: Scope) {
  return tapeMobileClient.cancelDownloads(scope.kind, scope.id);
}

/**
 * A tap on a track row that is not here: downloads it (again, for a missing
 * one; a failed one retries). One downloading is stopped, after asking.
 */
export async function pressFile(track: TrackRowDto) {
  const scope: Scope = { kind: "track", id: track.id };
  if (track.file !== "downloading") return requestDownload(scope);
  Alert.alert(track.title || "Download", "Stop downloading this track?", [
    { text: "Keep", style: "cancel" },
    { text: "Stop", style: "destructive", onPress: () => void cancelDownloads(scope) },
  ]);
}

/** A device can provide files if its last sync attempt reached it (as on desktop). */
function canProvide(device: DeviceDto) {
  return (
    device.sync.lastSyncedAtMs != null &&
    (device.sync.problem == null || device.sync.problem === "clockAhead")
  );
}

/** A remote file no reachable device reported having. */
export function unavailable(track: TrackRowDto, devices: DeviceDto[]) {
  return (
    track.file === "remote" &&
    !track.reportedOn.some((id) => devices.some((device) => device.id === id && canProvide(device)))
  );
}

/** What the removal's confirmation says of a plan. */
export function removalText(plan: RemovalPlanDto, playingTitle: string | null) {
  const kept = plan.playing != null ? 1 : 0;
  const removed = Math.max(0, plan.tracks - kept);
  const lines = [
    plan.tracks === 0
      ? "None of its files are on this phone."
      : `Frees ${kept > 0 ? "up to " : ""}${formatBytes(plan.bytes)}. The tracks stay in the ` +
        "library: you can download them again from another device.",
  ];
  if (plan.lastCopies > 0) {
    lines.push(
      plan.lastCopies === 1
        ? "1 track is only on this phone: removing it deletes the last copy."
        : `${tracksText(plan.lastCopies)} are only on this phone: removing them deletes the last copy.`,
    );
  }
  if (plan.playing != null) {
    lines.push(playingTitle ? `"${playingTitle}" is playing; it is kept.` : "The track playing is kept.");
  }
  return { body: lines.join("\n\n"), button: removed > 0 ? `Remove ${tracksText(removed)}` : null };
}

/**
 * Asks to remove `scope`'s files from this phone, with what it frees, the
 * last copies it deletes and the track playing it keeps; removes on yes.
 */
export async function confirmRemoval(scope: Scope, name: string) {
  const plan = await tapeMobileClient.planRemoval(scope);
  const player = currentApp()?.player;
  const text = removalText(plan, player != null && player.trackId === plan.playing ? player.title : null);
  Alert.alert(`Remove ${name} from this phone?`, text.body, [
    { text: "Cancel", style: "cancel" },
    ...(text.button == null
      ? []
      : [
          {
            text: text.button,
            style: "destructive" as const,
            onPress: () => void tapeMobileClient.deleteFiles(scope.kind, scope.id),
          },
        ]),
  ]);
}
