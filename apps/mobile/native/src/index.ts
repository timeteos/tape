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

/** Sort the listing by `attribute` first. "tagOrder" applies to tracks of one selected tag. */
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

export async function setLibraryVisibleRange(
  start: number,
  end: number,
): Promise<void> {
  await TapeMobileBridgeModule.setLibraryVisibleRange(start, end);
}

export async function setLocalOnly(localOnly: boolean): Promise<void> {
  await TapeMobileBridgeModule.setLocalOnly(localOnly);
}

export async function setSelectedTags(
  selectedTagIds: string[] | null,
): Promise<void> {
  await TapeMobileBridgeModule.setSelectedTags(
    selectedTagIds == null ? null : JSON.stringify(selectedTagIds),
  );
}

/** What a new tag starts with: a track, or the tracks of an album in its order. */
export type NewTagContent = { kind: "track" | "album"; id: string };

/** Create the tag and put its first content in it, in one command. */
export async function createTag(name: string, content: NewTagContent | null = null): Promise<void> {
  await TapeMobileBridgeModule.createTag(name, content?.kind ?? null, content?.id ?? null);
}

export async function renameTag(tagId: string, name: string): Promise<void> {
  await TapeMobileBridgeModule.renameTag(tagId, name);
}

export async function deleteTag(tagId: string): Promise<void> {
  await TapeMobileBridgeModule.deleteTag(tagId);
}

/** Pass null to clear the description. */
export async function setTagDescription(tagId: string, description: string | null): Promise<void> {
  await TapeMobileBridgeModule.setTagDescription(tagId, description);
}

/** The answer arrives in the snapshot's `trackTags`. */
export async function loadTrackTags(trackId: string): Promise<void> {
  await TapeMobileBridgeModule.loadTrackTags(trackId);
}

export async function toggleTrackTag(trackId: string, tagId: string): Promise<void> {
  await TapeMobileBridgeModule.toggleTrackTag(trackId, tagId);
}

export async function addAlbumToTag(tagId: string, albumId: string): Promise<void> {
  await TapeMobileBridgeModule.addAlbumToTag(tagId, albumId);
}

export async function addTracksToTag(tagId: string, trackIds: string[]): Promise<void> {
  await TapeMobileBridgeModule.addTracksToTag(tagId, JSON.stringify(trackIds));
}

/** Move tracks before or after another track in the tag, preserving their relative tag order. */
export async function moveTracksInTag(
  tagId: string,
  trackIds: string[],
  side: "before" | "after",
  anchorTrackId: string,
): Promise<void> {
  await TapeMobileBridgeModule.moveTracksInTag(tagId, JSON.stringify(trackIds), side, anchorTrackId);
}

/** Search the library; the answer arrives in the snapshot's `search`. */
export async function search(text: string): Promise<void> {
  await TapeMobileBridgeModule.search(text);
}

/** Start publishing the Home view in the snapshot. */
export async function showHome(): Promise<void> {
  await TapeMobileBridgeModule.showHome();
}

/** Stop publishing the Home view: the snapshot's `home` goes back to null. */
export async function hideHome(): Promise<void> {
  await TapeMobileBridgeModule.hideHome();
}

export async function showAlbum(albumId: string): Promise<void> {
  await TapeMobileBridgeModule.showAlbum(albumId);
}

export async function showArtist(artistId: string): Promise<void> {
  await TapeMobileBridgeModule.showArtist(artistId);
}

/** Play a track now, right after the current one; the tracklist and queue stay. */
export async function playTrack(trackId: string): Promise<void> {
  await TapeMobileBridgeModule.playTrack(trackId);
}

/** Play the complete current view; Rust supplies its source and starting track. */
export async function playView(random: boolean): Promise<void> {
  await TapeMobileBridgeModule.playView(random);
}

/** Play the local tracks in a collection independently of the current view. */
export async function playCollection(
  kind: "album" | "artist" | "tag",
  id: string,
  random: boolean,
): Promise<void> {
  await TapeMobileBridgeModule.playCollection(kind, id, random);
}

export async function togglePlayback(): Promise<void> {
  await TapeMobileBridgeModule.togglePlayback();
}

/** Seek within the current track, in milliseconds. */
export async function seekPlayback(positionMs: number): Promise<void> {
  await TapeMobileBridgeModule.seekPlayback(positionMs);
}

/**
 * An absolute, zero-based index in the tape (history, current and Next up)
 * or the added queue. Indices are unsigned 32-bit integers. Use places from
 * the latest snapshot since edits and playback can change which entry occupies an index.
 */
export type TracklistPlace = {
  kind: "tape" | "added";
  index: number;
};

/**
 * Request bounded pages starting at the given indices. Pass null for
 * tapeStart to follow the current track. The pages arrive in the snapshot.
 */
export async function readTracklistPage(tapeStart: number | null, addedStart: number): Promise<void> {
  await TapeMobileBridgeModule.readTracklistPage(tapeStart, addedStart);
}

/** Play a tape or queued entry. Activating a queued entry consumes it and earlier queued entries. */
export async function activateTracklistEntry(place: TracklistPlace): Promise<void> {
  await TapeMobileBridgeModule.activateTracklistEntry(place.kind, place.index);
}

/** Exchange two entries, including across the tape and queue. The current entry cannot be swapped. */
export async function swapTracklistPlaces(first: TracklistPlace, second: TracklistPlace): Promise<void> {
  await TapeMobileBridgeModule.swapTracklistPlaces(first.kind, first.index, second.kind, second.index);
}

/** Remove an entry at its absolute index in the added queue. */
export async function removeQueuedEntry(index: number): Promise<void> {
  await TapeMobileBridgeModule.removeQueuedEntry(index);
}

/** Remove all added entries. */
export async function clearQueue(): Promise<void> {
  await TapeMobileBridgeModule.clearQueue();
}

/** Remove the added queue and Next up while preserving history and the current track. */
export async function clearTracklist(): Promise<void> {
  await TapeMobileBridgeModule.clearTracklist();
}

export async function joinLibrary(code: string): Promise<void> {
  await TapeMobileBridgeModule.joinLibrary(code);
}

/** Queues leaving. The snapshot returns to setup when the library closes. */
export async function leaveLibrary(): Promise<void> {
  await TapeMobileBridgeModule.leaveLibrary();
}

// A scope is a kind ("track", "file", "album", "artist", "tags", "library")
// and the id of what it names (a JSON array for tags, "" for the library).
export async function download(scope: string, id: string): Promise<void> {
  await TapeMobileBridgeModule.download(scope, id);
}
export async function setAutoDownloadLibrary(keep: boolean): Promise<void> {
  await TapeMobileBridgeModule.setAutoDownloadLibrary(keep);
}

export async function setAutoDownloadTag(tagId: string, keep: boolean): Promise<void> {
  await TapeMobileBridgeModule.setAutoDownloadTag(tagId, keep);
}
/** Set the free-space margin in whole bytes. */
export async function setAutoDownloadMargin(bytes: number): Promise<void> {
  await TapeMobileBridgeModule.setAutoDownloadMargin(bytes);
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
/** JSON of the counts for local file removal. */
export async function planRemovalJson(scope: string, id: string): Promise<string> {
  return TapeMobileBridgeModule.planRemoval(scope, id);
}
/** JSON of what is on this device by "album", "artist" or "tag". */
export async function storageJson(kind: string): Promise<string> {
  return TapeMobileBridgeModule.storage(kind);
}

export async function listeningStatsJson(period: string, back: number): Promise<string> {
  return TapeMobileBridgeModule.listeningStats(period, back);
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
