import { requireNativeModule } from "expo";

const TapeMobileBridgeModule = requireNativeModule("TapeMobileBridge");

/**
 * The native module instance. Its `onSnapshotChanged` event carries `json`:
 * the whole state, or `{"patch": {...}}` of the views that changed.
 */
export const TapeMobileBridgeNativeModule = TapeMobileBridgeModule;

export async function getSnapshotJson(): Promise<string> {
  return TapeMobileBridgeModule.getSnapshot();
}

export async function setLibraryGroupBy(groupBy: string): Promise<void> {
  await TapeMobileBridgeModule.setLibraryGroupBy(groupBy);
}

/** Sort the `groupBy` listing ("track" or "album") by `attribute` first. */
export async function setLibrarySort(
  groupBy: string,
  attribute: string,
  ascending: boolean,
): Promise<void> {
  await TapeMobileBridgeModule.setLibrarySort(groupBy, attribute, ascending);
}

/** Close the album or artist page open over the listing. */
export async function closePage(): Promise<void> {
  await TapeMobileBridgeModule.closePage();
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

/** Search the library; the answer arrives in the snapshot's `search`. */
export async function search(text: string): Promise<void> {
  await TapeMobileBridgeModule.search(text);
}

export async function showAlbum(albumId: string): Promise<void> {
  await TapeMobileBridgeModule.showAlbum(albumId);
}

export async function showArtist(artistId: string): Promise<void> {
  await TapeMobileBridgeModule.showArtist(artistId);
}

export async function playTrack(trackId: string): Promise<void> {
  await TapeMobileBridgeModule.playTrack(trackId);
}

/** Play the complete current view; Rust supplies its source and starting track. */
export async function playView(random: boolean): Promise<void> {
  await TapeMobileBridgeModule.playView(random);
}

export async function togglePlayback(): Promise<void> {
  await TapeMobileBridgeModule.togglePlayback();
}

export async function seekPlayback(positionMs: number): Promise<void> {
  await TapeMobileBridgeModule.seekPlayback(positionMs);
}

export async function joinLibrary(code: string): Promise<void> {
  await TapeMobileBridgeModule.joinLibrary(code);
}

// Downloads. A scope is a kind ("track", "file", "album", "artist", "tag",
// "library") and the id of what it names ("" for the library).
export async function download(scope: string, id: string): Promise<void> {
  await TapeMobileBridgeModule.download(scope, id);
}
export async function cancelDownloads(scope: string, id: string): Promise<void> {
  await TapeMobileBridgeModule.cancelDownloads(scope, id);
}
export async function cancelAllDownloads(): Promise<void> {
  await TapeMobileBridgeModule.cancelAllDownloads();
}
export async function clearDownloadFailures(): Promise<void> {
  await TapeMobileBridgeModule.clearDownloadFailures();
}
export async function deleteFiles(scope: string, id: string): Promise<void> {
  await TapeMobileBridgeModule.deleteFiles(scope, id);
}
/** JSON of what downloading the scope would fetch, and the free space. */
export async function planDownloadJson(scope: string, id: string): Promise<string> {
  return TapeMobileBridgeModule.planDownload(scope, id);
}
/** JSON of what removing the scope's files would delete. */
export async function planRemovalJson(scope: string, id: string): Promise<string> {
  return TapeMobileBridgeModule.planRemoval(scope, id);
}
/** JSON of what is on this device by "album", "artist" or "tag". */
export async function storageJson(kind: string): Promise<string> {
  return TapeMobileBridgeModule.storage(kind);
}

export async function nextTrack(): Promise<void> { await TapeMobileBridgeModule.nextTrack(); }
export async function previousTrack(): Promise<void> { await TapeMobileBridgeModule.previousTrack(); }

export async function requestNotificationPermission(): Promise<void> { await TapeMobileBridgeModule.requestNotificationPermission(); }
export async function refreshNotificationPermission(): Promise<void> { await TapeMobileBridgeModule.refreshNotificationPermission(); }
export async function setNotificationPreferences(downloadErrors: boolean | null, nowPlaying: boolean | null): Promise<void> {
  await TapeMobileBridgeModule.setNotificationPreferences(downloadErrors, nowPlaying);
}

export async function confirmTracklistReplacement(requestId: string, replace: boolean): Promise<void> {
  await TapeMobileBridgeModule.confirmTracklistReplacement(requestId, replace);
}

export async function queueSource(kind: "track" | "album" | "tag", id: string, next: boolean): Promise<void> {
  await TapeMobileBridgeModule.queueSource(kind, id, next);
}
