import { describe, expect, test } from "bun:test";

import {
  HEADER_HEIGHT,
  ROW_HEIGHT,
  dropTarget,
  indexOf,
  layoutOf,
  moved,
  offsetOf,
  rowAt,
  rowTop,
  sourceOf,
  staying,
  stepMove,
  type Layout,
} from "./tracklistLayout";

/** History 0..2, current 2, Queue 3..5, Next up 5..7. */
const sample = layoutOf(7, 2, 2);

const shape = (layout: Layout) => ({ cur: layout.cur, queue: layout.queue, count: layout.count });

describe("moves", () => {
  test("follow the core's rules", () => {
    // History into the Queue's end: the current entry closes up.
    expect(shape(moved(sample, { from: 0, to: 4, queued: true })!)).toEqual(shape(layoutOf(7, 1, 3)));
    // Next up into History.
    expect(shape(moved(sample, { from: 6, to: 0, queued: false })!)).toEqual(shape(layoutOf(7, 3, 2)));
    // In place, across the Queue / Next up boundary.
    expect(shape(moved(sample, { from: 5, to: 5, queued: true })!)).toEqual(shape(layoutOf(7, 2, 3)));
    expect(moved(sample, { from: 2, to: 4, queued: false })).toBeNull();
    expect(moved(sample, { from: 0, to: 1, queued: true })).toBeNull();
    expect(moved(sample, { from: 6, to: 3, queued: false })).toBeNull();
    expect(staying(sample, 3)).toEqual({ from: 3, to: 3, queued: true });
  });

  test("show each entry in its new place", () => {
    const step = { from: 1, to: 4, queued: true };
    expect([0, 1, 2, 3, 4, 5, 6].map((position) => sourceOf(step, position))).toEqual([0, 2, 3, 4, 1, 5, 6]);
    expect(sourceOf(null, 3)).toBe(3);
  });
});

describe("a held row", () => {
  test("stays where it is held", () => {
    expect(dropTarget(sample, 4, rowTop(sample, 4))).toEqual(staying(sample, 4));
    expect(indexOf(sample, 4)).toBe(7);
  });

  test("drops where its place comes nearest", () => {
    expect(dropTarget(sample, 6, 0)).toEqual({ from: 6, to: 0, queued: false });
    const intoQueue = { from: 0, to: 2, queued: true };
    expect(dropTarget(sample, 0, rowTop(moved(sample, intoQueue)!, 2))).toEqual(intoQueue);
    expect(dropTarget(sample, 0, 10_000)).toEqual({ from: 0, to: 6, queued: false });
    // Never on the current entry.
    const over = dropTarget(sample, 6, rowTop(sample, 2))!;
    expect(moved(sample, over)!.cur).not.toBe(over.to);
  });

  test("held in place at the start of Next up, starts no Queue", () => {
    const layout = layoutOf(6, 2, 0);
    expect(dropTarget(layout, 3, rowTop(layout, 3))).toEqual({ from: 3, to: 3, queued: false });
  });

  test("dropped after the current entry with no Queue, joins Next up", () => {
    const layout = layoutOf(4, 1, 0);
    const first = { from: 3, to: 2, queued: false };
    expect(dropTarget(layout, 3, rowTop(moved(layout, first)!, 2))).toEqual(first);
    // From History too.
    const down = { from: 0, to: 1, queued: false };
    expect(dropTarget(layout, 0, rowTop(moved(layout, down)!, 1))).toEqual(down);
  });

  test("the Queue's only entry, held in place, stays in it", () => {
    const layout = layoutOf(4, 1, 1);
    expect(dropTarget(layout, 2, rowTop(layout, 2))).toEqual({ from: 2, to: 2, queued: true });
  });
});

test("a step up or down crosses the current entry and the Queue's edges", () => {
  // The first of the Queue goes up past the current entry, into History.
  expect(stepMove(sample, 3, -1)).toEqual({ from: 3, to: 2, queued: false });
  // The last of the Queue goes down out of it, in place.
  expect(stepMove(sample, 4, 1)).toEqual({ from: 4, to: 4, queued: false });
  expect(stepMove(sample, 5, -1)).toEqual({ from: 5, to: 5, queued: true });
  // The last of History goes down past the current entry, to the Queue's start.
  expect(stepMove(sample, 1, 1)).toEqual({ from: 1, to: 2, queued: true });
  expect(stepMove(sample, 0, -1)).toBeNull();
  expect(stepMove(sample, 6, 1)).toBeNull();
  expect(stepMove(sample, 2, 1)).toBeNull();
});

test("rowAt finds the row under a point, and no row on a header", () => {
  // History header, rows 0 and 1, Now playing header, row 2, Queue header, rows 3 and 4.
  expect(rowAt(sample, 10)).toBeNull();
  expect(rowAt(sample, HEADER_HEIGHT + ROW_HEIGHT + 5)).toEqual({
    role: "history",
    position: 1,
    top: HEADER_HEIGHT + ROW_HEIGHT,
  });
  expect(rowAt(sample, rowTop(sample, 4) + 1)).toEqual({ role: "queue", position: 4, top: rowTop(sample, 4) });
  expect(rowAt(sample, rowTop(sample, 2) + 1)?.role).toBe("current");
  expect(rowAt(sample, offsetOf(sample, sample.count))).toBeNull();
});

test("a step never starts a Queue", () => {
  const layout = layoutOf(4, 1, 0);
  expect(stepMove(layout, 0, 1)).toEqual({ from: 0, to: 1, queued: false });
  expect(stepMove(layout, 2, -1)).toEqual({ from: 2, to: 1, queued: false });
  // The Queue's only entry leaves it in place, or goes up into History.
  const one = layoutOf(4, 1, 1);
  expect(stepMove(one, 2, 1)).toEqual({ from: 2, to: 2, queued: false });
  expect(stepMove(one, 2, -1)).toEqual({ from: 2, to: 1, queued: false });
});
