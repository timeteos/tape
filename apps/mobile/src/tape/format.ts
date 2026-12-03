/** `a`, `a and b`, `a, b and c`. */
export function listText(items: readonly string[]) {
  return items.length <= 1 ? (items[0] ?? "") : `${items.slice(0, -1).join(", ")} and ${items[items.length - 1]}`;
}

/** "1 song", "3 songs". */
export function plural(count: number, noun: string) {
  return `${count} ${noun}${count === 1 ? "" : "s"}`;
}

/** A time in ms as "3:07", or "1:02:03" from an hour on. */
export function formatTime(ms: number) {
  const total = Math.max(0, Math.floor(ms / 1000));
  const hours = Math.floor(total / 3600);
  const minutes = Math.floor((total % 3600) / 60);
  const seconds = String(total % 60).padStart(2, "0");
  return hours > 0
    ? `${hours}:${String(minutes).padStart(2, "0")}:${seconds}`
    : `${minutes}:${seconds}`;
}

/**
 * How long ago `atMs` (ms since the Unix epoch) was, compactly: "now",
 * "12 min ago", "3 h ago", "2 d ago", "3 w ago", then the date.
 */
export function timeAgo(atMs: number) {
  const nowMs = Date.now();
  const minutes = Math.floor((nowMs - atMs) / 60_000);
  if (minutes <= 0) return "now";
  if (minutes < 60) return `${minutes} min ago`;
  const hours = Math.floor(minutes / 60);
  if (hours < 24) return `${hours} h ago`;
  const days = Math.floor(hours / 24);
  if (days < 7) return `${days} d ago`;
  if (days < 28) return `${Math.floor(days / 7)} w ago`;
  const date = new Date(atMs);
  const pad = (value: number) => String(value).padStart(2, "0");
  return `${date.getFullYear()}-${pad(date.getMonth() + 1)}-${pad(date.getDate())}`;
}
