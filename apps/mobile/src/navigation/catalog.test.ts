import { describe, expect, test } from "bun:test";

import { CatalogPlanner, topTarget, type Target } from "./catalog";

const tag: Target = { kind: "tag", id: "t" };
const album: Target = { kind: "album", id: "a" };
const artist: Target = { kind: "artist", id: "x" };
const home: Target = { kind: "home" };

/** Runs the planner until it has nothing to send, succeeding each time. */
function drain(planner: CatalogPlanner) {
  const sent: string[] = [];
  for (let step = planner.next(); step != null; step = planner.next()) {
    sent.push(step.command.kind);
    planner.finish(true);
  }
  return sent;
}

describe("target", () => {
  test("the table of ADR 0016", () => {
    expect(topTarget("home", null)).toEqual({ kind: "home" });
    expect(topTarget("library", null)).toEqual({ kind: "none" });
    expect(topTarget("search", null)).toEqual({ kind: "none" });
    expect(topTarget("home", { kind: "tag", id: "t", title: "T" })).toEqual(tag);
    expect(topTarget("library", { kind: "listing", group: "album" })).toEqual({ kind: "group", group: "album" });
    expect(topTarget("search", { kind: "album", id: "a", title: "A" })).toEqual(album);
    expect(topTarget("home", { kind: "artist", id: "x", title: "X" })).toEqual(artist);
  });
});

describe("planner", () => {
  test("one command per target", () => {
    const planner = new CatalogPlanner();
    planner.want(home, false);
    const step = planner.next();
    expect(step?.command).toEqual({ kind: "showHome" });
    planner.finish(true);
    planner.want(tag, false);
    expect(planner.next()?.command).toEqual({ kind: "showTag", tagId: "t" });
  });

  test("roots of the Library and Search send nothing", () => {
    const planner = new CatalogPlanner();
    planner.want({ kind: "none" }, false);
    expect(planner.next()).toBeNull();
  });

  test("a target that changes while a command runs is sent after it, the latest only", () => {
    const planner = new CatalogPlanner();
    planner.want(tag, false);
    expect(planner.next()?.command.kind).toBe("showTag");
    planner.want(album, false);
    expect(planner.next()).toBeNull(); // one at a time
    planner.want(artist, false);
    planner.finish(true);
    expect(drain(planner)).toEqual(["showArtist"]); // the album was never sent
  });

  test("a target that changes back meanwhile is not sent again", () => {
    const planner = new CatalogPlanner();
    planner.want(tag, false);
    planner.next();
    planner.want(album, false);
    planner.want(tag, false);
    planner.finish(true);
    expect(drain(planner)).toEqual([]);
  });

  test("the target last sent is not sent again", () => {
    const planner = new CatalogPlanner();
    planner.want(album, false);
    expect(drain(planner)).toEqual(["showAlbum"]);
    planner.want(album, false);
    expect(drain(planner)).toEqual([]);
    // The Library's root changes nothing: coming back to the same page sends nothing either.
    planner.want({ kind: "none" }, false);
    planner.want(album, false);
    expect(drain(planner)).toEqual([]);
  });

  test("going back to the page under sends its command", () => {
    const planner = new CatalogPlanner();
    planner.want(tag, false);
    drain(planner);
    planner.want(album, false);
    drain(planner);
    planner.want(tag, false);
    expect(drain(planner)).toEqual(["showTag"]);
  });

  test("the override starting and ending forget what was sent", () => {
    const planner = new CatalogPlanner();
    planner.want(tag, false);
    drain(planner);
    // The Add music sheet opens on its root: no command, but the view is its own now.
    planner.want({ kind: "none" }, true);
    expect(drain(planner)).toEqual([]);
    planner.want({ kind: "group", group: "track" }, true);
    expect(drain(planner)).toEqual(["showGroup"]);
    // It closes: the tag comes back although it is what was sent before the sheet.
    planner.want(tag, false);
    expect(drain(planner)).toEqual(["showTag"]);
  });

  test("a refused command is not retried until the target changes", () => {
    const planner = new CatalogPlanner();
    planner.want(album, false);
    expect(planner.next()).not.toBeNull();
    planner.finish(false);
    expect(planner.next()).toBeNull();
    planner.want(tag, false);
    expect(drain(planner)).toEqual(["showTag"]);
    planner.want(album, false);
    expect(drain(planner)).toEqual(["showAlbum"]);
  });

  test("a new attempt retries a refused command", () => {
    const planner = new CatalogPlanner();
    planner.want(album, false, 0);
    planner.next();
    planner.finish(false);
    planner.want(album, false, 0);
    expect(planner.next()).toBeNull();
    planner.want(album, false, 1);
    expect(drain(planner)).toEqual(["showAlbum"]);
  });

  test("a session that ends forgets what was sent and wanted, even from a command still running", () => {
    const planner = new CatalogPlanner();
    planner.want(album, false);
    drain(planner);
    planner.forget();
    expect(drain(planner)).toEqual([]);
    planner.want(album, false);
    expect(drain(planner)).toEqual(["showAlbum"]);

    planner.want(tag, false);
    planner.next();
    planner.forget();
    planner.finish(true); // ran for the old session
    expect(drain(planner)).toEqual([]); // nothing is sent once it ended
    planner.want(tag, false);
    expect(drain(planner)).toEqual(["showTag"]);
  });
});
