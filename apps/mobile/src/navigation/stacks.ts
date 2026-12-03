import { sameSubject, type Entry, type Route, type Tab } from "./routes";

/** Pure operations on the navigation state; the store holds the current one. */
export type NavState = {
  /** The tab shown. */
  shown: Tab;
  stacks: Record<Tab, Entry[]>;
  /** The next entry's number, for its key. */
  next: number;
};

export function initialState(): NavState {
  return { shown: "home", stacks: { home: [], library: [], search: [] }, next: 0 };
}

export function top(entries: readonly Entry[]): Entry | null {
  return entries.length > 0 ? entries[entries.length - 1] : null;
}

/**
 * `route` on top of `entries`: the page already on top (same kind and id) is
 * updated in place, any other is a new entry with `key`.
 */
export function pushEntry(entries: Entry[], route: Route, key: string): Entry[] {
  const last = top(entries);
  if (last != null && sameSubject(last.route, route)) {
    return [...entries.slice(0, -1), { key: last.key, route }];
  }
  return [...entries, { key, route }];
}

/** `entries` without the entry `key` and those over it. */
export function closeEntry(entries: Entry[], key: string): Entry[] {
  const at = entries.findIndex((entry) => entry.key === key);
  return at < 0 ? entries : entries.slice(0, at);
}

function withStack(state: NavState, tab: Tab, entries: Entry[]): NavState {
  return entries === state.stacks[tab] ? state : { ...state, stacks: { ...state.stacks, [tab]: entries } };
}

export function push(state: NavState, tab: Tab, route: Route): NavState {
  const entries = pushEntry(state.stacks[tab], route, `e${state.next}`);
  const added = entries.length > state.stacks[tab].length;
  return { ...withStack(state, tab, entries), next: added ? state.next + 1 : state.next };
}

export function close(state: NavState, tab: Tab, key: string): NavState {
  return withStack(state, tab, closeEntry(state.stacks[tab], key));
}

export function back(state: NavState, tab: Tab): NavState {
  const last = top(state.stacks[tab]);
  return last == null ? state : close(state, tab, last.key);
}

export function toRoot(state: NavState, tab: Tab): NavState {
  return state.stacks[tab].length === 0 ? state : withStack(state, tab, []);
}

export function setShown(state: NavState, tab: Tab): NavState {
  return state.shown === tab ? state : { ...state, shown: tab };
}

/** Every stack empty, as at the start; keys stay unique. */
export function reset(state: NavState): NavState {
  return { ...initialState(), shown: state.shown, next: state.next };
}
