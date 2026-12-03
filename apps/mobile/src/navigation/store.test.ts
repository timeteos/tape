import { beforeEach, describe, expect, test } from "bun:test";

import type { Route } from "./routes";
import { back, close, dismiss, getState, open, openFromPlayer, registerLeaveGuard, reset, setShown, toRoot } from "./store";

const album = (id: string): Route => ({ kind: "album", id, title: id });
const tag = (id: string): Route => ({ kind: "tag", id, title: id });

const stackOf = (tab: "home" | "library" | "search") => getState().stacks[tab];
const peek = getState;

beforeEach(() => {
  reset();
  setShown("home");
});

describe("leave guards", () => {
  test("without a guard everything acts at once", () => {
    open(tag("t"));
    open(album("a"));
    expect(stackOf("home")).toHaveLength(2);
    back("home");
    expect(stackOf("home")).toHaveLength(1);
    toRoot("home");
    expect(stackOf("home")).toHaveLength(0);
  });

  test("a guard that does not leave blocks back, open and toRoot", () => {
    open(tag("t"));
    const entry = stackOf("home")[0];
    registerLeaveGuard(entry.key, () => {});
    back("home");
    close("home", entry.key);
    toRoot("home");
    open(album("a"));
    expect(stackOf("home")).toHaveLength(1);
  });

  test("a guard that leaves lets the action through, once", () => {
    open(tag("t"));
    const entry = stackOf("home")[0];
    let asked = 0;
    registerLeaveGuard(entry.key, (leave) => {
      asked += 1;
      leave();
    });
    open(album("a"));
    expect(asked).toBe(1);
    expect(stackOf("home")).toHaveLength(2);
  });

  test("a guard answering later acts on the stack as it is then", () => {
    open(tag("t"));
    const entry = stackOf("home")[0];
    let leave = () => {};
    registerLeaveGuard(entry.key, (allow) => {
      leave = allow;
    });
    back("home");
    expect(stackOf("home")).toHaveLength(1);
    leave();
    expect(stackOf("home")).toHaveLength(0);
  });

  test("the guard of the top is the one asked for a page under it", () => {
    open(tag("t"));
    open(album("a"));
    const [under, top] = stackOf("home");
    let asked = "";
    registerLeaveGuard(under.key, () => { asked += "under"; });
    registerLeaveGuard(top.key, () => { asked += "top"; });
    close("home", under.key);
    expect(asked).toBe("top");
  });

  test("showing another tab asks no guard", () => {
    open(tag("t"));
    registerLeaveGuard(stackOf("home")[0].key, () => {});
    setShown("search");
    expect(peek().shown).toBe("search");
    setShown("home");
    expect(peek().shown).toBe("home");
  });

  test("opening the page already on top updates it without asking", () => {
    open(tag("t"));
    registerLeaveGuard(stackOf("home")[0].key, () => {});
    open({ kind: "tag", id: "t", title: "t", edit: 5 });
    expect(stackOf("home")).toHaveLength(1);
    expect(stackOf("home")[0].route).toEqual({ kind: "tag", id: "t", title: "t", edit: 5 });
  });

  test("an unregistered guard asks no more", () => {
    open(tag("t"));
    const unregister = registerLeaveGuard(stackOf("home")[0].key, () => {});
    unregister();
    back("home");
    expect(stackOf("home")).toHaveLength(0);
  });

  test("dismiss closes a page whose subject is gone, guard or not", () => {
    open(tag("t"));
    const entry = stackOf("home")[0];
    registerLeaveGuard(entry.key, () => {});
    dismiss("home", entry.key);
    expect(stackOf("home")).toHaveLength(0);
  });
});

describe("openFromPlayer", () => {
  test("pushes once the player is gone, after the guard", () => {
    open(tag("t"));
    let done = () => {};
    let shrunk = false;
    openFromPlayer(album("a"), (finish) => {
      shrunk = true;
      done = finish;
    });
    expect(shrunk).toBe(true);
    expect(stackOf("home")).toHaveLength(1);
    done();
    expect(stackOf("home")).toHaveLength(2);
  });

  test("a guard that refuses leaves the player as it was", () => {
    open(tag("t"));
    registerLeaveGuard(stackOf("home")[0].key, () => {});
    let shrunk = false;
    openFromPlayer(album("a"), () => {
      shrunk = true;
    });
    expect(shrunk).toBe(false);
  });
});
