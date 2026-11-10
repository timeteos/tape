import { useCallback, useEffect, useRef, useState } from "react";
import { useEvent } from "expo";
import { TapeMobileBridgeNativeModule } from "tape-mobile-bridge";

import { tapeMobileClient } from "./client";
import type { AppStateDto } from "./types";

/**
 * The app's snapshot, read again whenever Rust says a view changed. A read
 * that resolves after a later one is dropped, so an older snapshot never
 * replaces a newer one.
 */
export function useAppSnapshot() {
  const [state, setState] = useState<AppStateDto | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [retries, setRetries] = useState(0);
  const latestRead = useRef(0);

  const changed = useEvent(TapeMobileBridgeNativeModule, "onSnapshotChanged");
  useEffect(() => {
    const read = ++latestRead.current;
    tapeMobileClient.getSnapshot().then(
      (next) => {
        if (read !== latestRead.current) return;
        setState(next);
        setError(null);
      },
      (failure) => {
        if (read === latestRead.current) setError(errorMessage(failure));
      },
    );
  }, [changed, retries]);

  const refresh = useCallback(() => setRetries((count) => count + 1), []);
  return { state, error, refresh };
}

export function errorMessage(error: unknown) {
  return error instanceof Error ? error.message : String(error);
}

/** An image source for a path from Rust (a plain file path or a URL). */
export function imageUri(path: string) {
  return /^[a-z][a-z0-9+.-]*:\/\//i.test(path) ? path : `file://${path}`;
}
