import { requireNativeModule, requireNativeView } from "expo";
import type { ComponentType } from "react";
import { Platform, type ViewProps } from "react-native";
import type {
  CatalogVersion,
  LibraryCommand,
  NavigationVersion,
  PlaybackCommand,
  PlayerVersion,
  RailSideDto,
  RepeatDto,
  TracklistVersion,
} from "./library-command";

const TapeMobileBridgeModule = requireNativeModule("TapeMobileBridge");

/**
 * The native module instance. Its `onSnapshotChanged` event carries `json`:
 * the whole state, or `{"patch": {...}}` of the views that changed.
 */
export const TapeMobileBridgeNativeModule = TapeMobileBridgeModule;

export async function getSnapshotJson(): Promise<string> {
  return TapeMobileBridgeModule.getSnapshot();
}

export type {
  CatalogVersion,
  NavigationVersion,
  TracklistVersion,
  PlayerVersion,
  RepeatDto,
  LibraryGroupByDto,
  StackDto,
  RouteDto,
  RailSideDto,
  TrackSortAttributeDto,
  AlbumSortAttributeDto,
  DuelOutcomeDto,
  ShareSourceDto,
  LibraryCommand,
  PlaybackCommand,
} from "./library-command";

export async function dispatchLibrary(command: LibraryCommand): Promise<void> {
  await TapeMobileBridgeModule.dispatchLibrary(JSON.stringify(command));
}

export async function dispatchPlayback(command: PlaybackCommand): Promise<void> {
  await TapeMobileBridgeModule.dispatchPlayback(JSON.stringify(command));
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

/**
 * The picture at `path` (a file path, not a URI) becomes the tag's: the app
 * checks it and keeps its own copy.
 */
export async function setTagImage(tagId: string, path: string): Promise<void> {
  await TapeMobileBridgeModule.setTagImage(tagId, path);
}

/** A new generated picture: the path of a PNG file, not yet any tag's. */
export async function generatePicture(): Promise<string> {
  return TapeMobileBridgeModule.generatePicture();
}

/** Add the tracks of these albums, each in its order. */
export async function addAlbumsToTag(tagId: string, albumIds: string[]): Promise<void> {
  await TapeMobileBridgeModule.addAlbumsToTag(tagId, JSON.stringify(albumIds));
}

/** Add the tracks of these artists, each in its page's order. */
export async function addArtistsToTag(tagId: string, artistIds: string[]): Promise<void> {
  await TapeMobileBridgeModule.addArtistsToTag(tagId, JSON.stringify(artistIds));
}

export async function addTracksToTag(tagId: string, trackIds: string[]): Promise<void> {
  await TapeMobileBridgeModule.addTracksToTag(tagId, JSON.stringify(trackIds));
}

/** Take these tracks out of the tag; they stay in the library. */
export async function removeTracksFromTag(tagId: string, trackIds: string[]): Promise<void> {
  await TapeMobileBridgeModule.removeTracksFromTag(tagId, JSON.stringify(trackIds));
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

/** Record a clicked search item in this device's recent search history. */
export async function recordSearchHistory(
  kind: "artist" | "album" | "track",
  id: string,
): Promise<void> {
  await TapeMobileBridgeModule.recordSearchHistory(kind, id);
}

/** Forget this device's recent search history. */
export async function clearSearchHistory(): Promise<void> {
  await TapeMobileBridgeModule.clearSearchHistory();
}

/** Play a track now, right after the current one; the tracklist and queue stay. */
export async function playTrack(trackId: string): Promise<void> {
  await TapeMobileBridgeModule.playTrack(trackId);
}

/** Play the complete catalog view at `version`; Rust verifies `version` and supplies its source. */
export async function playView(version: CatalogVersion, random: boolean): Promise<void> {
  await dispatchPlayback({ kind: "playView", version, random });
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

/** Seek within the current track occurrence at `version`, in milliseconds. */
export async function seekPlayback(version: PlayerVersion, positionMs: number): Promise<void> {
  await dispatchPlayback({ kind: "seek", version, positionMs: Math.max(0, Math.round(positionMs)) });
}

/**
 * Request a bounded page starting at `start`.
 * Pass null to follow the current track. The page arrives in the snapshot.
 */
export async function readTracklistPage(start: number | null): Promise<void> {
  await dispatchPlayback({ kind: "readTracklistPage", start });
}

/** Play the track at `position` at `version` without changing tracklist order. */
export async function activateTracklistEntry(
  version: TracklistVersion,
  position: number,
  play: boolean,
): Promise<void> {
  await dispatchPlayback({ kind: "activateTracklistEntry", version, position, play });
}

/**
 * Move a non-current entry at `version` so that it ends at `to` (counted
 * after the move), in the Queue when `queued`.
 */
export async function moveTracklistEntry(
  version: TracklistVersion,
  from: number,
  to: number,
  queued: boolean,
): Promise<void> {
  await dispatchPlayback({ kind: "moveTracklistEntry", version, from, to, queued });
}

/** Remove a non-current entry at `position` at `version` (including history). */
export async function removeTracklistEntry(
  version: TracklistVersion,
  position: number,
): Promise<void> {
  await dispatchPlayback({ kind: "removeTracklistEntry", version, position });
}

/** Set the tracklist repeat mode ("off", "all", or "one"). */
export async function setRepeat(repeat: RepeatDto): Promise<void> {
  await dispatchPlayback({ kind: "setRepeat", repeat });
}

/** Remove all upcoming manually queued entries. */
export async function clearQueue(): Promise<void> {
  await TapeMobileBridgeModule.clearQueue();
}

/** Remove all upcoming entries while preserving history and the current track. */
export async function clearTracklist(): Promise<void> {
  await TapeMobileBridgeModule.clearTracklist();
}

export async function joinLibrary(code: string): Promise<void> {
  await TapeMobileBridgeModule.joinLibrary(code);
}

/** Queues creating a library with this phone as its only device. The snapshot goes to the library once it opens. */
export async function createLibrary(name: string): Promise<void> {
  await TapeMobileBridgeModule.createLibrary(name);
}

/** Queues leaving. The snapshot returns to setup when the library closes. */
export async function leaveLibrary(): Promise<void> {
  await TapeMobileBridgeModule.leaveLibrary();
}

export async function refreshDeviceName(): Promise<void> {
  await TapeMobileBridgeModule.refreshDeviceName();
}

/** Tell the app it is on screen or not: a device serves the others (sync, pairing, files) only in the foreground. */
export async function setForeground(foreground: boolean): Promise<void> {
  await TapeMobileBridgeModule.setForeground(foreground);
}

/** Trigger an immediate sync round with the library's other devices. */
export async function syncNow(): Promise<void> {
  await TapeMobileBridgeModule.syncNow();
}

/** Open an invitation to add a device to this library; its code arrives in `libraryInfo.invitationCode`. */
export async function inviteDevice(): Promise<void> {
  await TapeMobileBridgeModule.inviteDevice();
}

export async function cancelInvitation(): Promise<void> {
  await TapeMobileBridgeModule.cancelInvitation();
}

export async function removeDevice(deviceId: string): Promise<void> {
  await TapeMobileBridgeModule.removeDevice(deviceId);
}

// A scope is a kind ("track", "files", "album", "artist", "tags", "library")
// and the id of what it names (a JSON array for files and tags, "" for the library).
export async function download(scope: string, id: string): Promise<void> {
  await TapeMobileBridgeModule.download(scope, id);
}
export async function setAutoDownloadLibrary(keep: boolean): Promise<void> {
  await TapeMobileBridgeModule.setAutoDownloadLibrary(keep);
}

export async function setAutoDownloadTag(tagId: string, keep: boolean): Promise<void> {
  await TapeMobileBridgeModule.setAutoDownloadTag(tagId, keep);
}
/** Choose the theme: the system's appearance, or always light or dark. */
export async function setTheme(theme: "system" | "light" | "dark"): Promise<void> {
  await TapeMobileBridgeModule.setTheme(theme);
}

/** Choose the side of the scrollbar in listings. */
export async function setRailSide(side: RailSideDto): Promise<void> {
  await TapeMobileBridgeModule.setRailSide(side);
}
export async function setVolumeNormalization(on: boolean): Promise<void> {
  await TapeMobileBridgeModule.setVolumeNormalization(on);
}
/** Send the telemetry ping, or not. */
export async function setTelemetry(on: boolean): Promise<void> {
  await TapeMobileBridgeModule.setTelemetry(on);
}
export function appVersion(): string {
  return TapeMobileBridgeModule.appVersion();
}

/** Read without opening the library, including on startup errors. */
export async function recentLog(): Promise<string> {
  return TapeMobileBridgeModule.recentLog();
}

/** The telemetry ping this phone would send now, as indented JSON. */
export async function telemetryPreview(): Promise<string> {
  return TapeMobileBridgeModule.telemetryPreview();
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

export async function deleteTracks(scope: string, id: string): Promise<void> {
  await TapeMobileBridgeModule.deleteTracks(scope, id);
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

export async function listeningStatsJson(range: string): Promise<string> {
  return TapeMobileBridgeModule.listeningStats(range);
}

export async function nextTrack(): Promise<void> { await TapeMobileBridgeModule.nextTrack(); }
export async function previousTrack(): Promise<void> { await TapeMobileBridgeModule.previousTrack(); }

/**
 * iOS: the output button as iOS draws it, its symbol following the output in
 * use (lit in `activeColor` off the phone); a touch opens the system's picker.
 */
export const OutputPickerView: ComponentType<ViewProps & { color: string; activeColor: string }> | null =
  Platform.OS === "ios" ? requireNativeView("TapeMobileBridge") : null;

/** Android: open the system's output switcher (Bluetooth, Cast, the phone). */
export function showOutputSwitcher(): void { TapeMobileBridgeModule.showOutputSwitcher(); }

/** What sharing with a device nearby needs on. Location: only to look for a device over Bluetooth before Android 12. */
export type Radio = "wifi" | "bluetooth" | "location";

/** Android: whether it is on; "missing" on a device without it. */
export function radioState(radio: Radio): "on" | "turningOn" | "off" | "missing" {
  return TapeMobileBridgeModule.radioState(radio);
}

/** Android: open the system's screen that turns it on. Tape leaves the foreground until the user is back. */
export function showRadioScreen(radio: Radio): void { TapeMobileBridgeModule.showRadioScreen(radio); }

/**
 * Cancels the touch in progress: a popup it opened takes the gesture, and the
 * views behind (lists, swipes) take no more of it.
 */
export function cancelTouches(): void { TapeMobileBridgeModule.cancelTouches(); }

export async function requestNotificationPermission(): Promise<void> { await TapeMobileBridgeModule.requestNotificationPermission(); }
export async function refreshNotificationPermission(): Promise<void> { await TapeMobileBridgeModule.refreshNotificationPermission(); }
export async function setNotificationPreferences(downloadErrors: boolean): Promise<void> {
  await TapeMobileBridgeModule.setNotificationPreferences(downloadErrors);
}

export async function confirmTracklistReplacement(requestId: string, replace: boolean): Promise<void> {
  await TapeMobileBridgeModule.confirmTracklistReplacement(requestId, replace);
}

export async function queueSource(kind: "track" | "album" | "artist" | "tag", id: string, next: boolean): Promise<void> {
  await TapeMobileBridgeModule.queueSource(kind, id, next);
}
