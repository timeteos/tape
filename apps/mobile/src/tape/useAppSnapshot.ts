import { Alert } from "react-native";
import { useSyncExternalStore } from "react";
import type { EventSubscription } from "expo";
import { TapeMobileBridgeNativeModule } from "tape-mobile-bridge";

import type { CatalogVersion } from "tape-mobile-bridge";
import { tapeMobileClient } from "./client";
import type { AppDto, AppStateDto, DeviceDto, DownloadsDto, RailDto, RailRowDto, RailSideDto } from "./types";

/**
 * The app's state, one copy for every screen. Rust pushes it as it changes
 * (the whole state when the session changes, then the views that changed);
 * nothing here asks again, except the first read and a retry.
 */
let state: AppStateDto | null = null;
let error: string | null = null;
/** Counts the states received: a state arriving again, equal or not, is new. */
let version = 0;
const listeners = new Set<() => void>();
let subscription: EventSubscription | null = null;

type LibraryRailPatch = { version: CatalogVersion; rail: RailDto };
type Pushed = AppStateDto | { patch: Partial<AppDto> & { libraryRail?: LibraryRailPatch } };

function emit() {
  for (const listener of listeners) listener();
}

function onPushed({ json }: { json: string }) {
  const pushed = JSON.parse(json) as Pushed;
  if ("patch" in pushed) {
    // A patch before the first state is covered by the read that follows it.
    if (state?.state !== "home") return;
    const { libraryRail, ...rest } = pushed.patch;
    let app: AppDto = { ...state.app, ...rest };
    if (
      libraryRail != null &&
      app.library.version === libraryRail.version &&
      app.library.data.kind !== "home"
    ) {
      app = {
        ...app,
        library: {
          ...app.library,
          data: { ...app.library.data, rail: libraryRail.rail },
        },
      };
    }
    state = { state: "home", app };
  } else {
    state = pushed;
  }
  version += 1;
  error = null;
  showReplacement();
  showErrorNotice();
  emit();
}

let shownReplacement: string | null = null;
function showReplacement() {
  const requestId = state?.state === "home" ? state.app.tracklist.replacement : null;
  if (requestId == null) { shownReplacement = null; return; }
  const app = currentApp();
  const key = JSON.stringify([app?.remote.device, requestId]);
  if (shownReplacement === key) return;
  shownReplacement = key;
  const answer = (replace: boolean) => {
    if (shownReplacement !== key) return;
    void tapeMobileClient.confirmTracklistReplacement(requestId, replace).catch((failure) => {
      error = errorMessage(failure); emit();
    });
  };
  const target = app?.libraryInfo.devices.find(d => d.id === app.remote.device);
  Alert.alert(target ? `Replace the tracklist on ${target.name}?` : "Replace the tracklist?", "Erase the current tracklist, including history and added tracks, and play the new selection?", [
    { text: "Cancel", style: "cancel", onPress: () => answer(false) },
    { text: "Erase and play", style: "destructive", onPress: () => answer(true) },
  ], { cancelable: false });
}

let shownNotice: number | null = null;
let noticeOpen = false;
/**
 * An error the core reports, in an alert over whatever screen is shown. One at
 * a time: several tracks failing in a row do not pile up alerts.
 */
function showErrorNotice() {
  const notice = state?.state === "home" ? state.app.status.errorNotice : null;
  // Ids start again with each library session.
  if (notice == null) { shownNotice = null; return; }
  if (shownNotice === notice.id) return;
  shownNotice = notice.id;
  if (noticeOpen) return;
  noticeOpen = true;
  const closed = () => { noticeOpen = false; };
  Alert.alert("Tape", notice.text, [{ text: "OK", onPress: closed }], { cancelable: true, onDismiss: closed });
}

function read() {
  tapeMobileClient.getSnapshot().then(
    (next) => {
      // A push may have come first; it is as new.
      if (state == null) { state = next; version += 1; }
      showReplacement();
      showErrorNotice();
      error = null;
      emit();
    },
    (failure) => {
      error = errorMessage(failure);
      emit();
    },
  );
}

function subscribe(listener: () => void) {
  listeners.add(listener);
  if (subscription == null) {
    subscription = TapeMobileBridgeNativeModule.addListener("onSnapshotChanged", onPushed);
    read();
  }
  return () => {
    listeners.delete(listener);
    if (listeners.size === 0) {
      subscription?.remove();
      subscription = null;
    }
  };
}

export function useSnapshotValue<T>(select: (value: AppStateDto | null) => T): T {
  return useSyncExternalStore(subscribe, () => select(state));
}

export function useSnapshotError() {
  return useSyncExternalStore(subscribe, () => error);
}

export function refresh() {
  error = null;
  emit();
  read();
}

/** The current state, or `null` before the first one. */
export function useAppSnapshot() {
  const current = useSyncExternalStore(subscribe, () => state);
  const failure = useSyncExternalStore(subscribe, () => error);
  const pushes = useSyncExternalStore(subscribe, () => version);
  /** `pushes` counts the states received, so that a screen can tell that a new one came. */
  return { state: current, error: failure, pushes, refresh };
}

/** The app's views now, outside of rendering. */
export function currentApp(): AppDto | null {
  return state?.state === "home" ? state.app : null;
}

const NO_DEVICES: DeviceDto[] = [];

/** The library's members. */
export function useDevices(): DeviceDto[] {
  return useSyncExternalStore(subscribe, () =>
    state?.state === "home" ? state.app.libraryInfo.devices : NO_DEVICES,
  );
}

/** The app's views, while a library is open. */
export function useApp(): AppDto | null {
  const current = useSyncExternalStore(subscribe, () => state);
  return current?.state === "home" ? current.app : null;
}

/**
 * What a track can be added to: nothing while the tracklist is empty, the
 * tracklist (to play next), or a queue too (to play next or add to it).
 */
export type QueueState = "none" | "tracklist" | "queue";

/** What a track can be added to now; it changes only with the queue, not with every state. */
export function useQueueState(): QueueState {
  return useSyncExternalStore(subscribe, () => {
    if (state?.state !== "home" || state.app.tracklist.totalCount === 0) return "none";
    if (state.app.remote.device && !state.app.remote.connected) return "none";
    return state.app.tracklist.queueLen > 0 ? "queue" : "tracklist";
  });
}

/** The catalog rail's side; the phone's default, the right, until the app is there. */
export function useRailSide(): RailSideDto {
  return useSyncExternalStore(subscribe, () => currentApp()?.railSide ?? "right");
}

const NO_RAIL_ROWS: RailRowDto[] = [];

/** The rows a rail drag shows in the listing shown (ADR 0012). */
export function useRailRows(): readonly RailRowDto[] {
  return useSyncExternalStore(subscribe, () => currentApp()?.railRows ?? NO_RAIL_ROWS);
}

const NO_DOWNLOADS: DownloadsDto = {
  active: false,
  remaining: 0,
  remainingBytes: 0,
  done: 0,
  doneBytes: 0,
  coversRemaining: 0,
  coversDone: 0,
  bytesPerSecond: null,
  running: [],
  finished: [],
  failures: [],
  paused: null,
  message: null,
  removing: null,
  warning: null,
  autoDownloadStopped: null,
};

/** The downloads; a few times a second at most while files arrive. */
export function useDownloads(): DownloadsDto {
  return useSyncExternalStore(subscribe, () =>
    state?.state === "home" ? state.app.downloads : NO_DOWNLOADS,
  );
}

/**
 * The share received of a file being downloaded, 0 to 1 (1 once finished,
 * before its row says it is here), or `null` while it waits for its first
 * byte. Only the rows whose share changed render again.
 */
export function useReceived(blob: string | null): number | null {
  return useSyncExternalStore(subscribe, () => {
    if (blob == null || state?.state !== "home") return null;
    if (state.app.downloads.finished.includes(blob)) return 1;
    const file = state.app.downloads.running.find((running) => running.blob === blob);
    return file == null || file.received === 0 ? null : file.size > 0 ? Math.min(1, file.received / file.size) : 0;
  });
}

export function errorMessage(error: unknown) {
  return error instanceof Error ? error.message : String(error);
}
