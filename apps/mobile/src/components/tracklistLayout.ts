/**
 * The Tracklist page's list, worked out without drawing it: its sections
 * under their headers, where each row is, and where a held row would be
 * dropped. A drop moves the row (`moveTracklistEntry`), as the core does.
 */

/** A row's height, in dp. */
export const ROW_HEIGHT = 56;
/** A section header's height, in dp. */
export const HEADER_HEIGHT = 48;

export type Role = "history" | "current" | "queue" | "next";
export type Segment = { role: Role; label: string; start: number; count: number };
/** The list's order: History, Now playing, Queue and Next up, each under a header. */
export type Layout = {
  segments: Segment[];
  count: number;
  /** The current entry's tape index, or -1 when nothing is current. */
  cur: number;
  total: number;
  /** Entries in Queue (`cur + 1 .. cur + 1 + queue`). */
  queue: number;
};
export type Item =
  | { kind: "header"; segment: Segment }
  | { kind: "row"; role: Role; position: number };

/**
 * The entry at `from` moved so that it ends at `to` (counted after the
 * move), in the Queue when `queued`.
 */
export type Move = { from: number; to: number; queued: boolean };

/** The list of a tracklist `total` long, its current entry at `head`, with a Queue `queueLen` long. */
export function layoutOf(total: number, head: number | null, queueLen: number): Layout {
  const cur = head != null && head < total ? head : -1;
  const queueStart = cur + 1;
  const queue = Math.min(queueLen, Math.max(0, total - queueStart));
  const nextStart = queueStart + queue;
  const sections: [Role, string, number][] = [
    ["history", "History", Math.max(0, cur)],
    ["current", "Now playing", cur >= 0 ? 1 : 0],
    ["queue", "Queue", queue],
    ["next", "Next up", Math.max(0, total - nextStart)],
  ];
  const segments: Segment[] = [];
  let count = 0;
  for (const [role, label, rows] of sections) {
    if (rows === 0) continue;
    segments.push({ role, label, start: count, count: rows });
    count += 1 + rows;
  }
  return { segments, count, cur, total, queue };
}

export function rowPosition(layout: Layout, segment: Segment, listIndex: number) {
  "worklet";
  const i = listIndex - segment.start - 1;
  switch (segment.role) {
    case "history":
      return i;
    case "current":
      return layout.cur;
    case "queue":
      return layout.cur + 1 + i;
    case "next":
      return layout.cur + 1 + layout.queue + i;
  }
}

/** The list index of the row at a tape position, or -1. */
export function indexOf(layout: Layout, position: number) {
  for (const segment of layout.segments) {
    const first = rowPosition(layout, segment, segment.start + 1);
    if (position >= first && position < first + segment.count) {
      return segment.start + 1 + position - first;
    }
  }
  return -1;
}

/** Where a list index starts, in px from the top of the list. */
export function offsetOf(layout: Layout, listIndex: number) {
  let top = 0;
  for (const segment of layout.segments) {
    if (listIndex <= segment.start) return top;
    if (listIndex <= segment.start + segment.count) {
      return top + HEADER_HEIGHT + (listIndex - segment.start - 1) * ROW_HEIGHT;
    }
    top += HEADER_HEIGHT + segment.count * ROW_HEIGHT;
  }
  return top;
}

/** Where the row at a tape position starts, in px from the top of the list. */
export function rowTop(layout: Layout, position: number) {
  return offsetOf(layout, indexOf(layout, position));
}

/** The tape position of the row at `y` px from the top of the list; on a header, the row under it. */
export function positionAtY(layout: Layout, y: number) {
  let top = 0;
  for (const segment of layout.segments) {
    const bottom = top + HEADER_HEIGHT + segment.count * ROW_HEIGHT;
    if (y < bottom) {
      const row = Math.max(0, Math.floor((y - top - HEADER_HEIGHT) / ROW_HEIGHT));
      return rowPosition(layout, segment, segment.start + 1 + row);
    }
    top = bottom;
  }
  return layout.total - 1;
}

/**
 * The row at `y` px from the top of the list, with its top; null on a
 * header and past the last row. Run on the gesture's thread too.
 */
export function rowAt(layout: Layout, y: number): { role: Role; position: number; top: number } | null {
  "worklet";
  let top = 0;
  for (const segment of layout.segments) {
    const rows = top + HEADER_HEIGHT;
    const bottom = rows + segment.count * ROW_HEIGHT;
    if (y < bottom) {
      if (y < rows) return null;
      const row = Math.floor((y - rows) / ROW_HEIGHT);
      return {
        role: segment.role,
        position: rowPosition(layout, segment, segment.start + 1 + row),
        top: rows + row * ROW_HEIGHT,
      };
    }
    top = bottom;
  }
  return null;
}

export function itemAt(layout: Layout, listIndex: number): Item {
  const segment =
    layout.segments.find((s) => listIndex < s.start + 1 + s.count) ??
    layout.segments[layout.segments.length - 1];
  if (listIndex === segment.start) return { kind: "header", segment };
  return {
    kind: "row",
    role: segment.role,
    position: rowPosition(layout, segment, listIndex),
  };
}

export function sameMove(a: Move | null, b: Move | null) {
  return a === b || (a != null && b != null && a.from === b.from && a.to === b.to && a.queued === b.queued);
}

/** The tape position whose entry shows at `position` once `step` is made. */
export function sourceOf(step: Move | null, position: number) {
  if (step == null) return position;
  if (position === step.to) return step.from;
  const without = position < step.to ? position : position - 1;
  return without < step.from ? without : without + 1;
}

/** The current entry and the Queue's end with the entry at `from` taken out. */
function without(layout: Layout, from: number) {
  const head = layout.cur < 0 ? -1 : layout.cur - (from < layout.cur ? 1 : 0);
  let queueEnd = layout.cur + 1 + layout.queue;
  if (from < queueEnd) queueEnd -= 1;
  return { head, queueEnd };
}

/**
 * The list once `step` is made, or null when the core refuses it: before
 * the current entry, the row is in History (not queued); after it, in the
 * Queue when `queued` (no further than its end, which may start a Queue),
 * else in Next up (no earlier than the Queue's end).
 */
export function moved(layout: Layout, step: Move): Layout | null {
  const { from, to, queued } = step;
  if (from < 0 || to < 0 || from >= layout.total || to >= layout.total || from === layout.cur) {
    return null;
  }
  let { head, queueEnd } = without(layout, from);
  if (head >= 0 && to <= head) {
    if (queued) return null;
    head += 1;
    queueEnd += 1;
  } else if (queued) {
    if (to > queueEnd) return null;
    queueEnd += 1;
  } else if (to < queueEnd) {
    return null;
  }
  return layoutOf(layout.total, head < 0 ? null : head, queueEnd - (head + 1));
}

/** The move that leaves the entry at `from` where it is. */
export function staying(layout: Layout, from: number): Move {
  const queueStart = layout.cur + 1;
  return { from, to: from, queued: from >= queueStart && from < queueStart + layout.queue };
}

/**
 * The places the entry at `from` can go, a section at a time, in the order
 * they show: History up to the current entry, the Queue, Next up. With no
 * Queue, there is none to go to: a Queue starts from the track menu. The
 * Queue's only entry keeps its place in it.
 */
function places(layout: Layout, from: number): [queued: boolean, first: number, last: number][] {
  const { head, queueEnd } = without(layout, from);
  const sections: [boolean, number, number][] = [];
  if (head >= 0) sections.push([false, 0, head]);
  if (queueEnd > head + 1 || staying(layout, from).queued) sections.push([true, head + 1, queueEnd]);
  sections.push([false, queueEnd, layout.total - 1]);
  return sections;
}

/**
 * Where the entry at `from`, held with its top at `cardTop` px from the top
 * of the list, would be dropped: wherever its place comes nearest the card.
 * It never lands on the current entry, nor starts a Queue.
 */
export function dropTarget(layout: Layout, from: number, cardTop: number): Move | null {
  if (from < 0 || from >= layout.total || from === layout.cur) return null;
  // Its own place first: another as near (Next up's start, at the end of the
  // Queue) does not take it.
  let best: Move | null = staying(layout, from);
  let bestDistance = Math.abs(rowTop(layout, from) - cardTop);
  for (const [queued, first, last] of places(layout, from)) {
    // Every place of a section has the same list around it.
    const around = moved(layout, { from, to: first, queued });
    if (around == null) continue;
    const to = Math.max(first, Math.min(last, positionAtY(around, cardTop + ROW_HEIGHT / 2)));
    const distance = Math.abs(rowTop(around, to) - cardTop);
    if (distance < bestDistance) {
      best = { from, to, queued };
      bestDistance = distance;
    }
  }
  return best;
}

/**
 * The move one place up (`-1`) or down (`1`) from where the entry at `from`
 * is, past the current entry and across the Queue's edges; null at an end
 * and for the current entry.
 */
export function stepMove(layout: Layout, from: number, direction: -1 | 1): Move | null {
  if (from < 0 || from >= layout.total || from === layout.cur) return null;
  const here = staying(layout, from);
  const sections = places(layout, from);
  const i = sections.findIndex(
    ([queued, first, last]) => queued === here.queued && here.to >= first && here.to <= last,
  );
  if (i < 0) return null;
  const [queued, first, last] = sections[i];
  if (direction < 0 && here.to > first) return { from, to: here.to - 1, queued };
  if (direction > 0 && here.to < last) return { from, to: here.to + 1, queued };
  const other = sections[i + direction];
  if (other == null) return null;
  return { from, to: direction < 0 ? other[2] : other[1], queued: other[0] };
}
