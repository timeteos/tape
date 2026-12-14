import type { SharedIconName } from "@/src/components/SharedIcon";
import type { DevicePlatformDto, SyncStateDto } from "./types";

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

const MONTHS = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];

/** When the last sync ended, as on the desktop: the time today, the day this year, else the date. */
function lastSyncedText(atMs: number | null): string {
  if (atMs == null) return "never synced";
  const when = new Date(atMs);
  const now = new Date();
  const pad = (value: number) => String(value).padStart(2, "0");
  const time = `${pad(when.getHours())}:${pad(when.getMinutes())}`;
  if (when.toDateString() === now.toDateString()) return `today ${time}`;
  if (when.getFullYear() === now.getFullYear()) return `${MONTHS[when.getMonth()]} ${when.getDate()} ${time}`;
  return `${when.getFullYear()}-${pad(when.getMonth() + 1)}-${pad(when.getDate())}`;
}

/** The words of the status column. */
export function syncStatusText(state: SyncStateDto): string {
  switch (state.kind) {
    case "syncing": return "Syncing…";
    case "pairing": return `Pairing ${state.percent}%`;
    case "lastSynced": return lastSyncedText(state.atMs);
    case "error": return "Failed";
  }
}
