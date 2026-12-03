import { describe, expect, test } from "bun:test";

import type { CatalogPageTarget, Route, TagRoute } from "./routes";
import * as stacks from "./stacks";

const album = (id: string, extra: Partial<CatalogPageTarget> = {}): Route => ({
  kind: "album",
  id,
  title: id,
  ...extra,
});
const artist = (id: string): Route => ({ kind: "artist", id, title: id });
const tag = (id: string, extra: Partial<TagRoute> = {}): Route => ({ kind: "tag", id, title: id, ...extra });

const routes = (state: stacks.NavState, tab: "home" | "library" | "search") =>
  state.stacks[tab].map((entry) => entry.route);

describe("push", () => {
  test("opening the page on top updates it instead of stacking a copy", () => {
    let state = stacks.push(stacks.initialState(), "search", album("a"));
    const key = state.stacks.search[0].key;
    state = stacks.push(state, "search", album("a", { highlightTrackId: "t1" }));
    expect(state.stacks.search).toHaveLength(1);
    expect(state.stacks.search[0].key).toBe(key);
    expect(routes(state, "search")[0]).toEqual(album("a", { highlightTrackId: "t1" }));
  });

  test("the same album under another page is a new entry", () => {
    let state = stacks.push(stacks.initialState(), "home", album("a"));
    state = stacks.push(state, "home", artist("x"));
    state = stacks.push(state, "home", album("a"));
    expect(state.stacks.home).toHaveLength(3);
    expect(new Set(state.stacks.home.map((entry) => entry.key)).size).toBe(3);
  });

  test("an album and a tag of the same id are different pages", () => {
    let state = stacks.push(stacks.initialState(), "home", album("1"));
    state = stacks.push(state, "home", tag("1"));
    expect(state.stacks.home).toHaveLength(2);
  });

  test("a tag asked to edit again updates the one on top with a new token", () => {
    let state = stacks.push(stacks.initialState(), "library", tag("t", { edit: 1 }));
    state = stacks.push(state, "library", tag("t", { edit: 2 }));
    expect(state.stacks.library).toHaveLength(1);
    expect(state.stacks.library[0].route).toEqual(tag("t", { edit: 2 }));
  });

  test("stacks are independent per tab", () => {
    let state = stacks.push(stacks.initialState(), "home", album("a"));
    state = stacks.push(state, "library", { kind: "listing", group: "album" });
    expect(state.stacks.home).toHaveLength(1);
    expect(state.stacks.library).toHaveLength(1);
    expect(state.stacks.search).toHaveLength(0);
  });
});

describe("back and close", () => {
  test("Home, tag, album, artist, then back three times", () => {
    let state = stacks.initialState();
    state = stacks.push(state, "home", tag("t"));
    state = stacks.push(state, "home", album("a"));
    state = stacks.push(state, "home", artist("x"));
    expect(routes(state, "home").map((route) => route.kind)).toEqual(["tag", "album", "artist"]);
    state = stacks.back(state, "home");
    expect(routes(state, "home").map((route) => route.kind)).toEqual(["tag", "album"]);
    state = stacks.back(state, "home");
    expect(routes(state, "home").map((route) => route.kind)).toEqual(["tag"]);
    state = stacks.back(state, "home");
    expect(routes(state, "home")).toEqual([]);
    expect(stacks.back(state, "home")).toBe(state);
  });

  test("closing an entry by key pops it and those over it", () => {
    let state = stacks.initialState();
    state = stacks.push(state, "home", tag("t"));
    state = stacks.push(state, "home", album("a"));
    state = stacks.push(state, "home", artist("x"));
    const middle = state.stacks.home[1].key;
    state = stacks.close(state, "home", middle);
    expect(routes(state, "home")).toEqual([tag("t")]);
  });

  test("closing an unknown key changes nothing", () => {
    const state = stacks.push(stacks.initialState(), "home", tag("t"));
    expect(stacks.close(state, "home", "nope")).toBe(state);
  });

  test("keys stay unique after a close", () => {
    let state = stacks.push(stacks.initialState(), "home", album("a"));
    const first = state.stacks.home[0].key;
    state = stacks.back(state, "home");
    state = stacks.push(state, "home", album("a"));
    expect(state.stacks.home[0].key).not.toBe(first);
  });
});

describe("toRoot, setShown and reset", () => {
  test("toRoot empties one stack", () => {
    let state = stacks.initialState();
    state = stacks.push(state, "home", tag("t"));
    state = stacks.push(state, "home", album("a"));
    state = stacks.push(state, "search", album("b"));
    state = stacks.toRoot(state, "home");
    expect(state.stacks.home).toEqual([]);
    expect(state.stacks.search).toHaveLength(1);
  });

  test("setShown only changes the tab shown", () => {
    let state = stacks.push(stacks.initialState(), "home", tag("t"));
    state = stacks.setShown(state, "library");
    expect(state.shown).toBe("library");
    expect(state.stacks.home).toHaveLength(1);
  });

  test("reset empties every stack and keeps keys unique", () => {
    let state = stacks.push(stacks.initialState(), "home", tag("t"));
    const used = state.stacks.home[0].key;
    state = stacks.push(state, "search", album("a"));
    state = stacks.reset(state);
    expect(state.stacks).toEqual({ home: [], library: [], search: [] });
    state = stacks.push(state, "home", tag("t"));
    expect(state.stacks.home[0].key).not.toBe(used);
  });
});
