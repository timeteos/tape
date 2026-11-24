import { useCallback, useEffect, useRef, useState } from "react";

import { tapeMobileClient } from "./client";
import { errorMessage } from "./useAppSnapshot";
import type { TagDto, TagsDto } from "./types";

/**
 * What the Library shows, as the core's tag selection: `null` is all the
 * music, `[]` the songs without a tag, else the songs with all these tags.
 */
export type TagChoice = string[] | null;

/** The selection the core has now. */
export function currentChoice(tags: TagsDto): TagChoice {
  return tags.hasActiveFilter
    ? tags.tags.filter((tag) => tag.selected).map((tag) => tag.id)
    : null;
}

/** `choice` with `id` added, or removed when it is there: no tag left is all the music. */
export function toggled(choice: TagChoice, id: string): TagChoice {
  if (choice == null || choice.length === 0) return [id];
  if (!choice.includes(id)) return [...choice, id];
  const rest = choice.filter((other) => other !== id);
  return rest.length > 0 ? rest : null;
}

/**
 * `choice` as the tags there are now: one whose tags are all gone is all the
 * music, as the core makes it, and not the songs without a tag, which only
 * `[]` is.
 */
export function surviving(choice: TagChoice, tags: TagDto[]): TagChoice {
  if (choice == null || choice.length === 0) return choice;
  const kept = choice.filter((id) => tags.some((tag) => tag.id === id));
  return kept.length > 0 ? kept : null;
}

/** Whether these are the same selections, whatever the order of the tags. */
export function sameChoice(a: TagChoice, b: TagChoice) {
  return a == null || b == null
    ? a === b
    : a.length === b.length && a.every((id) => b.includes(id));
}

/** The selection as a key that does not depend on the order the tags are in. */
export function choiceKey(choice: TagChoice) {
  return choice ? `tags:${[...choice].sort().join(",")}` : "all";
}

/** How long the core has to show a selection that was asked for, once it took the request. */
const GRACE_MS = 3000;

/**
 * The selection the user is choosing, in front of the core's, which takes
 * its time to follow. Taps start from what was asked for last (`choice`), so
 * that quick ones all count, and the checks show it at once.
 *
 * What is asked for goes to the core one request at a time: while one is in
 * flight (the core has not taken it), the later ones wait, and only the
 * latest is sent after it, since the ones between are of no use any more.
 * What was asked for is kept until the core's selection is that one, with
 * nothing in flight: a snapshot of an earlier request, that happens to be what
 * was asked for last, settles nothing.
 *
 * The core takes a request when it queues it, and fails it later, by
 * publishing an error and keeping the selection it had. So what was asked for
 * is given up when the core publishes another error than the one it had, or
 * when its selection is not that one after a while, and `onGiveUp` tells why.
 */
export function useTagSelection({
  tags,
  lastError,
  onAsk,
  onGiveUp,
}: {
  tags: TagsDto | undefined;
  /** The error the core published last. */
  lastError: string | null;
  /** A selection is asked for: the Library starts its transition. */
  onAsk: () => void;
  /** What was asked for is not coming: `message` is the error, null when the core said nothing. */
  onGiveUp: (message: string | null) => void;
}) {
  const [wanted, setWanted] = useState<{ choice: TagChoice } | null>(null);
  const [requesting, setRequesting] = useState(false);
  // What the requests see, which is not a render's: the latest wanted, the
  // one last sent (not to send it twice), whether one is in flight.
  const wantedNow = useRef<{ choice: TagChoice } | null>(null);
  const sent = useRef<{ choice: TagChoice } | null>(null);
  const inFlight = useRef(false);
  // `send`, for the request that ends to call it again.
  const sendNext = useRef<() => void>(() => {});
  const errorNow = useRef(lastError);
  const errorWhenSent = useRef(lastError);
  useEffect(() => {
    errorNow.current = lastError;
  }, [lastError]);
  const core = tags ? currentChoice(tags) : null;
  const asked = wanted && surviving(wanted.choice, tags?.tags ?? []);

  const forget = useCallback(() => {
    wantedNow.current = null;
    sent.current = null;
    setWanted(null);
  }, []);
  const send = useCallback(() => {
    const next = wantedNow.current;
    if (inFlight.current || next == null) return;
    if (sent.current && sameChoice(sent.current.choice, next.choice)) return;
    sent.current = next;
    inFlight.current = true;
    errorWhenSent.current = errorNow.current;
    setRequesting(true);
    tapeMobileClient.setSelectedTags(next.choice).then(
      () => {
        inFlight.current = false;
        setRequesting(false);
        sendNext.current();
      },
      (error) => {
        inFlight.current = false;
        setRequesting(false);
        forget();
        onGiveUp(errorMessage(error));
      },
    );
  }, [forget, onGiveUp]);
  useEffect(() => {
    sendNext.current = send;
  }, [send]);
  const ask = useCallback(
    (choice: TagChoice) => {
      // Another selection than the ones before, which were settled: a request is new.
      if (wantedNow.current == null) sent.current = null;
      wantedNow.current = { choice };
      setWanted({ choice });
      onAsk();
      send();
    },
    [onAsk, send],
  );

  // The core shows what was asked for last, and has nothing in flight: it is the core's now.
  useEffect(() => {
    if (wanted && !requesting && sameChoice(asked, core)) {
      // eslint-disable-next-line react-hooks/set-state-in-effect
      forget();
    }
  }, [wanted, requesting, asked, core, forget]);
  // The core took the requests, and failed one, or does not show the selection.
  useEffect(() => {
    if (wanted == null || requesting) return;
    if (lastError != null && lastError !== errorWhenSent.current) {
      forget();
      onGiveUp(lastError);
      return;
    }
    const timer = setTimeout(() => {
      forget();
      onGiveUp(null);
    }, GRACE_MS);
    return () => clearTimeout(timer);
  }, [wanted, requesting, lastError, forget, onGiveUp]);

  return { choice: wanted ? asked : core, ask };
}
