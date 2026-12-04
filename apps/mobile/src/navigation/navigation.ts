import { act } from "@/src/components/Downloads";
import { askLeaveGuard } from "./guards";
import { sameRoute, type Entry, type OpenPage, type Route } from "./routes";
import { tapeMobileClient } from "@/src/tape/client";
import type { StackDto } from "@/src/tape/types";
import { currentApp, useApp } from "@/src/tape/useAppSnapshot";
import type { LibraryCommand } from "tape-mobile-bridge";

/**
 * The phone's side of the page stacks (ADR 0016): the core keeps them and the
 * app reads them from the snapshot (`useStack`), says what the user did
 * (these functions) and keeps the leave guards, asked before a command that
 * would cover or close a page. A push carries the version of its stack's
 * pages the user saw (ADR 0015): the core drops it if they changed since (a
 * second tap before the first page arrives). A close names its entry: a
 * second one for the same page does nothing.
 */
const NONE: Entry[] = [];

/** The stack shown, as the app last said (the tab bar, the Add music sheet): for the player and the sheet. */
let shown: StackDto = "home";

/** The pages of `stack`, from the bottom. */
export function useStack(stack: StackDto): Entry[] {
  return useApp()?.navigation.stacks[stack] ?? NONE;
}

function entries(stack: StackDto): Entry[] {
  return currentApp()?.navigation.stacks[stack] ?? NONE;
}

/** The library session the app is in. */
function session() {
  return currentApp()?.libraryInfo.databasePath ?? null;
}

/** The last command sent: the bridge runs calls concurrently, so each waits for the one before. */
let sending: Promise<unknown> = Promise.resolve();

function send(command: LibraryCommand) {
  const sent = sending.then(() => tapeMobileClient.dispatchLibrary(command));
  sending = sent.catch(() => undefined);
  act(() => sent);
}

/** The version of `stack`'s pages now, which a push on it carries. */
function version(stack: StackDto) {
  return currentApp()?.navigation.versions[stack];
}

/** Runs `leave` once the page on top of `stack` allows it, unless the library session changed meanwhile. */
function guarded(stack: StackDto, leave: () => void) {
  const opened = session();
  askLeaveGuard(entries(stack).at(-1)?.id, () => {
    if (session() === opened) leave();
  });
}

/** Whether opening `route` on `stack` only updates the page on top, which stays. */
function updatesTop(stack: StackDto, route: Route) {
  const top = entries(stack).at(-1);
  return top != null && sameRoute(top.route, route);
}

/** Opens a page on `stack`; `sent` runs when the command is sent (not when a guard refuses). */
function push(stack: StackDto, route: Route, title: string, track?: string, sent?: () => void) {
  const go = () => {
    // Read after the guard: its page's edits are dropped, the push must apply.
    const pages = version(stack);
    if (pages == null) return;
    sent?.();
    send({ kind: "push", version: pages, stack, route, title, track: track ?? null });
  };
  if (updatesTop(stack, route)) go();
  else guarded(stack, go);
}

/** Opens pages on `stack`, or updates the page on top if it is that page. */
export function opener(stack: StackDto): OpenPage {
  return (route, title, track) => push(stack, route, title, track);
}

/** The tag whose page the next push opens already editing, in its session. */
let editRequest: { tagId: string; session: string | null } | null = null;

/** Opens a tag's page on `stack` in edit mode. */
export function openEditingTag(stack: StackDto, tagId: string, title: string) {
  const route: Route = { kind: "tag", id: tagId };
  const asked = updatesTop(stack, route)
    ? undefined
    : () => {
        editRequest = { tagId, session: session() };
      };
  push(stack, route, title, undefined, asked);
}

/** Whether the page of `tagId` that mounts now was opened to edit it. */
export function takeEditRequest(tagId: string): boolean {
  const requested = editRequest?.tagId === tagId && editRequest.session === session();
  editRequest = null;
  return requested;
}

/** Closes the entry `entryId` of `stack` and those over it. */
export function close(stack: StackDto, entryId: number) {
  if (!entries(stack).some((entry) => entry.id === entryId)) return;
  guarded(stack, () => send({ kind: "close", stack, entry: entryId }));
}

/** Closes the page on top of `stack`. */
export function back(stack: StackDto) {
  const top = entries(stack).at(-1);
  if (top != null) close(stack, top.id);
}

/** Closes every page of `stack`. */
export function toRoot(stack: StackDto) {
  if (entries(stack).length === 0) return;
  guarded(stack, () => send({ kind: "closeAll", stack }));
}

/** Shows `stack` (the tab bar says it from the navigator's state); no guard is asked. */
export function setShown(stack: StackDto) {
  shown = stack;
  send({ kind: "showStack", stack });
}

/**
 * Shows the Add music sheet's stack; the result closes it and shows the stack
 * that was under it, unless the library session ended meanwhile.
 */
export function showPicker(): () => void {
  const under = shown;
  const opened = session();
  setShown("picker");
  return () => {
    if (session() !== opened) return;
    send({ kind: "closeAll", stack: "picker" });
    setShown(under);
  };
}

/**
 * Opens a page from the player, on the stack shown. The guard of the page on
 * top is asked while the player is still up (a refusal leaves it as it was);
 * then `shrink` closes the player and calls `done` once its screen is gone,
 * which pushes, unless another stack is shown by then or the session changed
 * (the core drops a push for a stack of an ended session).
 */
export function openFromPlayer(
  route: Route,
  title: string,
  track: string | undefined,
  shrink: (done: () => void) => void,
) {
  const stack = shown;
  const proceed = () => {
    const pages = version(stack);
    if (pages == null) return;
    shrink(() => {
      if (shown !== stack) return;
      send({ kind: "push", version: pages, stack, route, title, track: track ?? null });
    });
  };
  if (updatesTop(stack, route)) proceed();
  else guarded(stack, proceed);
}
