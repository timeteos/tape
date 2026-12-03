import { useSyncExternalStore } from "react";

import { sameTarget, topTarget, type Target } from "./catalog";
import { sameSubject, type Entry, type Route, type Tab } from "./routes";
import * as stacks from "./stacks";

/**
 * The navigation state of the tabs, outside of React: the player, menus and
 * tabs open pages without props or route parameters. It is the only code
 * that changes the stacks (see ADR 0016).
 */
let state = stacks.initialState();
const listeners = new Set<() => void>();

/**
 * What the catalog has to show, whether the Add music sheet decides it, and
 * the user's attempt at it: a new attempt sends again a command that failed.
 */
export type CatalogView = { target: Target; overridden: boolean; attempt: number };

/** Increases at each library session: what was asked in one does not reach the next. */
let session = 0;
let override: { owner: string; target: Target } | null = null;
let attempt = 0;
let catalogView = computeCatalogView();
/** The command for `target` failed: its page shows `message` and Try again. */
export type CatalogFailure = { target: Target; message: string };
let failure: CatalogFailure | null = null;

function computeCatalogView(): CatalogView {
  if (override != null) return { target: override.target, overridden: true, attempt };
  const tab = state.shown;
  return { target: topTarget(tab, stacks.top(state.stacks[tab])?.route ?? null), overridden: false, attempt };
}

function commit(next: stacks.NavState) {
  state = next;
  const view = computeCatalogView();
  // The same view keeps its object: the driver reads it as a snapshot.
  if (
    view.overridden !== catalogView.overridden ||
    view.attempt !== catalogView.attempt ||
    !sameTarget(view.target, catalogView.target)
  ) {
    catalogView = view;
  }
  emit();
}

function emit() {
  for (const listener of listeners) listener();
}

function subscribe(listener: () => void) {
  listeners.add(listener);
  return () => {
    listeners.delete(listener);
  };
}

/** The state now, outside of rendering. */
export function getState(): stacks.NavState {
  return state;
}

/** The pages over a tab's root, from the bottom. */
export function useStack(tab: Tab): Entry[] {
  return useSyncExternalStore(subscribe, () => state.stacks[tab]);
}

/** What the catalog has to show now (the catalog driver's input). */
export function useCatalogView(): CatalogView {
  return useSyncExternalStore(subscribe, getCatalogView);
}

/** [`useCatalogView`] outside of rendering: it may have changed since. */
export function getCatalogView(): CatalogView {
  return catalogView;
}

/** The catalog command that failed last, if the next one has not succeeded since. */
export function useCatalogFailure(): CatalogFailure | null {
  return useSyncExternalStore(subscribe, () => failure);
}

/** Called by the catalog driver after each command: `null` when it succeeded. */
export function reportCatalogFailure(next: CatalogFailure | null) {
  if (next === failure) return;
  failure = next;
  emit();
}

/** Sends again the command of the catalog's target, after it failed. */
export function retryCatalog() {
  attempt += 1;
  failure = null;
  commit(state);
}

// --- Leave guards -----------------------------------------------------------

/**
 * Asked before a page with a guard is left: it calls `leave` once the page
 * may be left (after ending what it keeps, such as a tag's edit), or never.
 */
export type LeaveGuard = (leave: () => void) => void;

const guards = new Map<string, LeaveGuard>();

/** Registers the guard of the entry `entryKey`, replacing its previous one; returns how to remove it. */
export function registerLeaveGuard(entryKey: string, guard: LeaveGuard): () => void {
  guards.set(entryKey, guard);
  return () => {
    if (guards.get(entryKey) === guard) guards.delete(entryKey);
  };
}

/** Runs `leave` once the page on top of `tab` allows it. */
function guarded(tab: Tab, leave: () => void) {
  const last = stacks.top(state.stacks[tab]);
  const guard = last == null ? undefined : guards.get(last.key);
  if (guard == null) leave();
  else guard(leave);
}

/** Whether opening `route` on `tab` only updates the page on top, which stays. */
function updatesTop(tab: Tab, route: Route) {
  const last = stacks.top(state.stacks[tab]);
  return last != null && sameSubject(last.route, route);
}

// --- Actions ----------------------------------------------------------------

/** Opens a page on the tab shown, or updates the page on top if it is that page. */
export function open(route: Route) {
  const tab = state.shown;
  const push = () => commit(stacks.push(state, tab, route));
  if (updatesTop(tab, route)) push();
  else guarded(tab, push);
}

/** Closes the entry `key` of `tab` and those over it. */
export function close(tab: Tab, key: string) {
  if (!state.stacks[tab].some((entry) => entry.key === key)) return;
  guarded(tab, () => commit(stacks.close(state, tab, key)));
}

/** Closes the page on top of `tab`. */
export function back(tab: Tab) {
  const last = stacks.top(state.stacks[tab]);
  if (last != null) close(tab, last.key);
}

/** Closes every page of `tab`. */
export function toRoot(tab: Tab) {
  if (state.stacks[tab].length === 0) return;
  guarded(tab, () => commit(stacks.toRoot(state, tab)));
}

/** Closes a page whose subject is gone: nothing asks. */
export function dismiss(tab: Tab, key: string) {
  commit(stacks.close(state, tab, key));
}

/** The tab shown, as the navigator says; no guard is asked. */
export function setShown(tab: Tab) {
  commit(stacks.setShown(state, tab));
}

/**
 * Opens a page from the player. The guard of the page on top is asked while
 * the player is still up (a refusal leaves it as it was); then `shrink`
 * closes the player and calls `done` once its screen is gone, which pushes.
 */
export function openFromPlayer(route: Route, shrink: (done: () => void) => void) {
  const tab = state.shown;
  const began = session;
  // A session that ended while the player shrank took its stacks with it.
  const proceed = () => shrink(() => {
    if (session === began) commit(stacks.push(state, tab, route));
  });
  if (updatesTop(tab, route)) proceed();
  else guarded(tab, proceed);
}

/** The Add music sheet (`owner`) decides what the catalog shows while it is open; `null` ends it. */
export function setCatalogOverride(owner: string, target: Target | null) {
  if (target == null) {
    if (override?.owner !== owner) return;
    override = null;
  } else {
    override = { owner, target };
  }
  commit(state);
}

/** The session ended or changed: every stack goes. */
export function reset() {
  session += 1;
  guards.clear();
  override = null;
  failure = null;
  commit(stacks.reset(state));
}
