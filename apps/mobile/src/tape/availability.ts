import type { AppDto, SearchTrackDto, TrackRowDto } from "./types";

type Target = Pick<AppDto["remote"], "device" | "connected">;
type Files = AppDto["availability"];
type Reports = Pick<AppDto, "remote" | "availability"> & {
  tags: Pick<AppDto["tags"], "reportedDevice" | "reported">;
  search: Pick<AppDto["search"], "results" | "history">;
};
type Subject = { kind: "album" | "artist" | "tag" | "track"; id: string; blob?: string | null };

export function searchPlayable(track: Pick<SearchTrackDto, "playableOn" | "local">, remote: Target | null) {
  return remote?.device ? remote.connected && remote.device === track.playableOn : track.local;
}

/** Count exactly the rows in scope, including an artist's subset of a compilation. */
export function availableTracks(tracks: Pick<TrackRowDto, "file" | "blob">[], files: Files) {
  return tracks.filter(t => files ? t.blob != null && files.blobs[t.blob] : t.file === "local").length;
}

export function tagCount(app: Reports, id: string) {
  return app.tags.reportedDevice === app.remote.device ? app.tags.reported[id] ?? 0 : 0;
}

/** Search and the tracklist have their own windows, independent of the catalog. */
export function remotePlayable(app: Reports, subject: Subject) {
  const { remote, availability, search } = app;
  if (!remote.device || !remote.connected) return false;
  const files = availability?.device === remote.device ? availability : null;
  switch (subject.kind) {
    case "tag": return tagCount(app, subject.id) > 0;
    case "artist": return (files?.artists[subject.id] ?? 0) > 0;
    case "track":
      if (subject.blob != null) return files?.blobs[subject.blob] === true;
      if (remote.available.includes(subject.id)) return true;
      break;
    case "album":
      if (files && subject.id in files.albums) return files.albums[subject.id] > 0;
      break;
  }
  return [...search.results, ...search.history].some(hit =>
    hit.kind !== "artist" && hit.kind === subject.kind && hit.id === subject.id && hit.playableOn === remote.device);
}
