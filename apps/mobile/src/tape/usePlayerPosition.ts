import { useEffect, useState } from "react";

import type { PlayerDto } from "./types";

/** The track's position at `nowMs`, in ms: the pushed one, moved on by the time since. */
export function positionAt(player: PlayerDto, nowMs: number) {
  if (player.positionMoving) {
    return player.positionMs + Math.max(0, nowMs - player.positionAtMs);
  }
  return player.positionMs;
}

/**
 * The player's position, updated every `intervalMs` while it moves (Rust
 * pushes the position only when it jumps, not as it goes). The current time
 * is state, not read during render: the React Compiler memoizes render by its
 * inputs, and would otherwise keep the first position computed.
 */
export function usePlayerPosition(player: PlayerDto | null, intervalMs: number) {
  const [now, setNow] = useState(() => Date.now());
  const moving = player != null && player.positionMoving;
  useEffect(() => {
    if (!moving) return;
    const timer = setInterval(() => setNow(Date.now()), intervalMs);
    return () => clearInterval(timer);
  }, [moving, intervalMs]);
  // A position pushed after the last tick counts from when it was true.
  return player == null ? 0 : positionAt(player, Math.max(now, player.positionAtMs));
}
