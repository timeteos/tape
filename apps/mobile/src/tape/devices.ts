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

/** "just now", "5 min ago", "3 h ago", "2 days ago", then a date. */
function relativeTime(thenMs: number, nowMs: number): string {
  const minutes = Math.floor((nowMs - thenMs) / 60_000);
  if (minutes <= 0) return "Synced just now";
  if (minutes < 60) return `Synced ${minutes} min ago`;
  const hours = Math.floor(minutes / 60);
  if (hours < 24) return `Synced ${hours} h ago`;
  const days = Math.floor(hours / 24);
  if (days === 1) return "Synced 1 day ago";
  if (days < 7) return `Synced ${days} days ago`;
  const date = new Date(thenMs);
  const pad = (value: number) => String(value).padStart(2, "0");
  return `Synced on ${date.getFullYear()}-${pad(date.getMonth() + 1)}-${pad(date.getDate())}`;
}

/** One line about syncing with another device, and whether it is a problem. */
export function syncStatus(sync: DeviceSyncDto, nowMs: number): { text: string; problem: boolean } {
  const { progress } = sync;
  if (progress) {
    if (progress.toSend > 0) return { text: `sending ${progress.sent}/${progress.toSend}`, problem: false };
    if (progress.toReceive > 0) return { text: `receiving ${progress.received}/${progress.toReceive}`, problem: false };
    return { text: "syncing", problem: false };
  }
  switch (sync.problem) {
    case "unreachable": return { text: "not reachable", problem: true };
    case "interrupted": return { text: "sync interrupted", problem: true };
    case "libraryNotOpen": return { text: "library not open there", problem: true };
    case "clockAhead": return { text: "a clock is ahead: check the dates", problem: true };
    case "failed": return { text: `sync failed: ${sync.message ?? "unknown reason"}`, problem: true };
    default:
      return {
        text: sync.lastSyncedAtMs == null ? "Never synced" : relativeTime(sync.lastSyncedAtMs, nowMs),
        problem: false,
      };
  }
}
