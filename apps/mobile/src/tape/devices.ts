import type { SharedIconName } from "@/src/components/SharedIcon";
import type { DevicePlatformDto, DeviceSyncDto } from "./types";

/** The icon and the words for a device's kind and system, as on the desktop. */
export function platformInfo(platform: DevicePlatformDto | null): { icon: SharedIconName; label: string } {
  switch (platform) {
    case "linux": return { icon: "osLinux", label: "Computer · Linux" };
    case "macOs": return { icon: "osApple", label: "Computer · macOS" };
    case "windows": return { icon: "osWindows", label: "Computer · Windows" };
    case "android": return { icon: "osAndroid", label: "Phone · Android" };
    case "ios": return { icon: "osApple", label: "Phone · iOS" };
    default: return { icon: "devices", label: "Unknown device" };
  }
}

/** Formatted local datetime of the last successful sync ("Last synced: YYYY-MM-DD HH:MM" or "Last synced: Never"). */
export function lastSyncedText(lastSyncedAtMs: number | null): string {
  if (lastSyncedAtMs == null) return "Last synced: Never";
  const date = new Date(lastSyncedAtMs);
  const pad = (value: number) => String(value).padStart(2, "0");
  return `Last synced: ${date.getFullYear()}-${pad(date.getMonth() + 1)}-${pad(date.getDate())} ${pad(date.getHours())}:${pad(date.getMinutes())}`;
}

/** Active sync progress or problem with another device, or null when idle and healthy. */
export function liveSyncStatus(sync: DeviceSyncDto): { text: string; problem: boolean } | null {
  const { progress } = sync;
  if (progress) {
    if (progress.toSend > 0) return { text: `Sending ${progress.sent}/${progress.toSend}`, problem: false };
    if (progress.toReceive > 0) return { text: `Receiving ${progress.received}/${progress.toReceive}`, problem: false };
    return { text: "Syncing…", problem: false };
  }
  switch (sync.problem) {
    case "unreachable": return { text: "Not reachable", problem: true };
    case "interrupted": return { text: "Sync interrupted", problem: true };
    case "libraryNotOpen": return { text: "Library not open there", problem: true };
    case "clockAhead": return { text: "A clock is ahead: check the dates", problem: true };
    case "failed": return { text: `Sync failed: ${sync.message ?? "unknown reason"}`, problem: true };
    default: return null;
  }
}
