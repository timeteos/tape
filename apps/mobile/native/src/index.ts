import { requireNativeModule } from "expo";

const TapeMobileBridgeModule = requireNativeModule("TapeMobileBridge");

/** The native module instance — use with `useEvent` to subscribe to events. */
export const TapeMobileBridgeNativeModule = TapeMobileBridgeModule;

export async function getSnapshotJson(): Promise<string> {
  return TapeMobileBridgeModule.getSnapshot();
}

export async function setSearchQuery(query: string): Promise<void> {
  await TapeMobileBridgeModule.setSearchQuery(query);
}

export async function setLibraryGroupBy(groupBy: string): Promise<void> {
  await TapeMobileBridgeModule.setLibraryGroupBy(groupBy);
}

export async function setLibraryTrackVisibleRange(
  start: number,
  end: number,
): Promise<void> {
  await TapeMobileBridgeModule.setLibraryTrackVisibleRange(start, end);
}

export async function setSelectedTags(
  selectedTagIds: string[] | null,
): Promise<void> {
  await TapeMobileBridgeModule.setSelectedTags(
    selectedTagIds == null ? null : JSON.stringify(selectedTagIds),
  );
}

export async function refreshLibrary(): Promise<void> {
  await TapeMobileBridgeModule.refreshLibrary();
}

export async function selectTrack(trackId: string): Promise<void> {
  await TapeMobileBridgeModule.selectTrack(trackId);
}

export async function playTrack(trackId: string): Promise<void> {
  await TapeMobileBridgeModule.playTrack(trackId);
}

export async function activateTrackFromView(
  trackId: string,
  shuffling: boolean,
): Promise<void> {
  await TapeMobileBridgeModule.activateTrackFromView(trackId, shuffling);
}

export async function togglePlayback(): Promise<void> {
  await TapeMobileBridgeModule.togglePlayback();
}

export async function seekPlayback(positionMs: number): Promise<void> {
  await TapeMobileBridgeModule.seekPlayback(positionMs);
}

export async function downloadTrack(trackId: string): Promise<void> {
  await TapeMobileBridgeModule.downloadTrack(trackId);
}

export async function joinLibrary(code: string): Promise<void> {
  await TapeMobileBridgeModule.joinLibrary(code);
}
export async function downloadLibrary(): Promise<void> { await TapeMobileBridgeModule.downloadLibrary(); }
export async function nextTrack(): Promise<void> { await TapeMobileBridgeModule.nextTrack(); }
export async function previousTrack(): Promise<void> { await TapeMobileBridgeModule.previousTrack(); }

export async function requestNotificationPermission(): Promise<void> { await TapeMobileBridgeModule.requestNotificationPermission(); }
export async function refreshNotificationPermission(): Promise<void> { await TapeMobileBridgeModule.refreshNotificationPermission(); }
export async function setNotificationPreferences(downloadErrors: boolean | null, nowPlaying: boolean | null): Promise<void> {
  await TapeMobileBridgeModule.setNotificationPreferences(downloadErrors, nowPlaying);
}
