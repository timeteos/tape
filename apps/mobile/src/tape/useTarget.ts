import type { AppDto } from "./types";
import { tagCount } from "./availability";
import { currentApp, useSnapshotValue } from "./useAppSnapshot";

export function useRemote() {
  return useSnapshotValue(s => s?.state === "home" ? s.app.remote : null);
}

// null means local. During a switch, never show the previous device's files.
const empty: NonNullable<AppDto["availability"]> = { device: "", blobs: {}, artists: {}, albums: {} };
export function targetFiles(app = currentApp()) {
  const id = app?.remote.device;
  if (id == null) return null;
  return app?.availability?.device === id ? app.availability : empty;
}

export function useTargetFiles() {
  return useSnapshotValue(s => targetFiles(s?.state === "home" ? s.app : null));
}

export function reported(files: ReturnType<typeof targetFiles>, blob?: string | null) {
  return files == null ? null : blob != null && files.blobs[blob] === true;
}

export function useQueueAvailability(id: string) {
  return useSnapshotValue(s => {
    const remote = s?.state === "home" ? s.app.remote : null;
    return remote?.device == null ? null : remote.available.includes(id);
  });
}

export function useRemoteTagCount(id?: string) {
  return useSnapshotValue(s => s?.state === "home" && s.app.remote.device && id
    ? tagCount(s.app, id) : null);
}
