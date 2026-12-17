import { expect, test } from "bun:test";
import { availableTracks, remotePlayable, searchPlayable } from "./availability";

const remote = { device: "desktop", connected: true, available: [], summaries: {} };
const availability = { device: "desktop", blobs: { one: true }, albums: { mix: 1 }, artists: { guest: 1 } };

test("search swipes follow the selected player even if only one device has the file", () => {
  const track = { local: false, playableOn: "desktop" };
  expect(searchPlayable(track, remote)).toBe(true);
  expect(searchPlayable(track, null)).toBe(false);
  expect(searchPlayable({ local: true, playableOn: null }, remote)).toBe(false);
  expect(searchPlayable(track, { ...remote, connected: false })).toBe(false);
  expect(searchPlayable(track, { ...remote, device: "other" })).toBe(false);
});

test("the guest's one track is complete even when the compilation is partial", () => {
  const guest = [{ file: "remote" as const, blob: "one" }];
  const album = [...guest, { file: "local" as const, blob: "two" }];
  expect(availableTracks(guest, availability)).toBe(guest.length);
  expect(availableTracks(album, availability)).toBeLessThan(album.length);
  expect(availableTracks(guest, null)).toBe(0);
});

test("only collections with files reported by the selected player can be queued", () => {
  const app = {
    remote, availability,
    tags: { reportedDevice: "desktop", reported: { favourites: 1 } },
    search: { results: [], history: [] },
  };
  for (const [kind, id] of [["album", "mix"], ["artist", "guest"], ["tag", "favourites"]] as const) {
    expect(remotePlayable(app, { kind, id })).toBe(true);
    expect(remotePlayable(app, { kind, id: "empty" })).toBe(false);
    expect(remotePlayable({ ...app, remote: { ...remote, device: "other" } }, { kind, id })).toBe(false);
    expect(remotePlayable({ ...app, remote: { ...remote, connected: false } }, { kind, id })).toBe(false);
  }
});
