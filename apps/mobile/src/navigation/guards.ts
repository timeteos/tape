/**
 * Asked before a page with a guard is left: it calls `leave` once the page
 * may be left (after ending what it keeps, such as a tag's edit), or never.
 */
export type LeaveGuard = (leave: () => void) => void;

const guards = new Map<number, LeaveGuard>();

/** Registers the guard of the entry `entryId`, replacing its previous one; returns how to remove it. */
export function registerLeaveGuard(entryId: number, guard: LeaveGuard): () => void {
  guards.set(entryId, guard);
  return () => {
    if (guards.get(entryId) === guard) guards.delete(entryId);
  };
}

/** Runs `leave` once the entry `entryId` (the top of its stack, if any) allows it. */
export function askLeaveGuard(entryId: number | undefined, leave: () => void) {
  const guard = entryId == null ? undefined : guards.get(entryId);
  if (guard == null) leave();
  else guard(leave);
}
