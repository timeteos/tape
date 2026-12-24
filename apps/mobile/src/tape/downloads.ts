import { errorAlert } from "@/src/components/BugReport";
import { Alert } from "react-native";
import { router } from "expo-router";

import { tapeMobileClient, type Scope } from "./client";
import type { DeviceDto, DownloadPlanDto, RemovalPlanDto, TrackRowDto } from "./types";
import { currentApp, errorMessage } from "./useAppSnapshot";

const UNITS = ["B", "KB", "MB", "GB", "TB"];

/** `bytes` in `UNITS[unit]`: one decimal under 100 (none for bytes). */
function amount(bytes: number, unit: number): string {
  const value = bytes / 1000 ** unit;
  return unit === 0 || value >= 99.95 ? value.toFixed(0) : value.toFixed(1);
}

/** The unit `bytes` reads best in, rounded before choosing. */
function unitOf(bytes: number): number {
  let unit = 0;
  while (unit < UNITS.length - 1 && Number(amount(bytes, unit)) >= 1000) unit += 1;
  return unit;
}

/** "46.0 MB", "1.4 GB", as on desktop. */
export function formatBytes(bytes: number): string {
  const unit = unitOf(bytes);
  return `${amount(bytes, unit)} ${UNITS[unit]}`;
}

/** "494/657 MB": a part of a whole, in the whole's unit. */
export function formatBytesOf(part: number, whole: number): string {
  const unit = unitOf(whole);
  return `${amount(part, unit)}/${amount(whole, unit)} ${UNITS[unit]}`;
}

/** "820 KB/s", "12.4 MB/s", as on desktop. */
export function formatSpeed(bytesPerSecond: number): string {
  return `${formatBytes(bytesPerSecond)}/s`;
}

export function tracksText(count: number) {
  return count === 1 ? "1 track" : `${count} tracks`;
}

/** The share done, 0 to 1. */
export function fraction(done: number, total: number) {
  return total > 0 ? Math.min(1, Math.max(0, done / total)) : 0;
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
        { text: "Manage storage", onPress: () => router.push("/settings/storage") },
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
  if (track.file !== "downloading" && track.file !== "pending") return requestDownload(scope);
  Alert.alert(track.title || "Download", "Stop downloading this track?", [
    { text: "Keep", style: "cancel" },
    { text: "Stop", style: "destructive", onPress: () => void cancelDownloads(scope) },
  ]);
}

/** A remote file no reachable device reported having. */
export function unavailable(track: TrackRowDto, devices: DeviceDto[]) {
  return (
    track.file === "remote" &&
    !track.reportedOn.some((id) => devices.some((device) => device.id === id && device.sync.canProvideFiles))
  );
}

/** What the removal's confirmation says of a plan. */
export function removalText(plan: RemovalPlanDto, playingTitle: string | null) {
  const kept = plan.playing != null ? 1 : 0;
  const removed = Math.max(0, plan.tracks - kept);
  const lines = [
    plan.tracks > 0
      ? `Frees ${kept > 0 ? "up to " : ""}${formatBytes(plan.bytes)}. The tracks stay in the ` +
        "library: you can download them again from another device."
      : plan.autoKept > 0 || plan.playing != null
        ? "There are no files to remove."
        : "None of its files are on this phone.",
  ];
  if (plan.lastCopies > 0) {
    lines.push(
      plan.lastCopies === 1
        ? "1 track is only on this phone: removing it deletes the last copy."
        : `${tracksText(plan.lastCopies)} are only on this phone: removing them deletes the last copy.`,
    );
  }
  if (plan.autoKept > 0) {
    const [verb, pronoun] = plan.autoKept === 1 ? ["stays", "it"] : ["stay", "them"];
    lines.push(
      `${tracksText(plan.autoKept)} ${verb} on this phone because automatic downloads keep ${pronoun}. ` +
        `Change your Downloads settings to remove ${pronoun}.`,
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

/** Confirms deletion of the scope from the library on every device. */
export async function confirmDeleteTracks(scope: Scope, name: string) {
  const { scopeTracks } = await tapeMobileClient.planRemoval(scope);
  Alert.alert(
    `Delete "${name}"?`,
    `This deletes ${tracksText(scopeTracks)} from the library on all your devices, and ${scopeTracks === 1 ? "its file" : "their files"} on this device. This cannot be undone.`,
    [
      { text: "Cancel", style: "cancel" },
      {
        text: "Delete",
        style: "destructive",
        onPress: () => {
          tapeMobileClient.deleteTracks(scope.kind, scope.id).catch((error: unknown) => {
            errorAlert("Could not delete from library", errorMessage(error));
          });
        },
      },
    ],
  );
}
