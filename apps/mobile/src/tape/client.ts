import type {
  AppStateDto,
  DownloadPlanDto,
  ListeningStatsDto,
  RemovalPlanDto,
  StatsPeriodDto,
  StorageDto,
} from "./types";
import * as bridge from "tape-mobile-bridge";

/** What a download or a removal is about: a kind and an id ("" for the library). */
export type Scope = {
  kind: "track" | "files" | "album" | "artist" | "tags" | "library";
  id: string;
};

/** The tracks whose audio files these are (failed downloads, to retry). */
export const filesScope = (blobs: string[]): Scope => ({ kind: "files", id: JSON.stringify(blobs) });

/** The scope of one tag: the tracks with all of the tags in the list. */
export const tagScope = (id: string): Scope => ({ kind: "tags", id: JSON.stringify([id]) });

export type StorageKind = "album" | "artist" | "tag";

export const tapeMobileClient = {
  ...bridge,
  async getSnapshot(): Promise<AppStateDto> {
    return JSON.parse(await bridge.getSnapshotJson()) as AppStateDto;
  },
  async planDownload(scope: Scope): Promise<DownloadPlanDto> {
    return JSON.parse(await bridge.planDownloadJson(scope.kind, scope.id)) as DownloadPlanDto;
  },
  async planRemoval(scope: Scope): Promise<RemovalPlanDto> {
    return JSON.parse(await bridge.planRemovalJson(scope.kind, scope.id)) as RemovalPlanDto;
  },
  async storage(kind: StorageKind): Promise<StorageDto> {
    return JSON.parse(await bridge.storageJson(kind)) as StorageDto;
  },
  async listeningStats(period: StatsPeriodDto, back: number): Promise<ListeningStatsDto> {
    return JSON.parse(await bridge.listeningStatsJson(period, back)) as ListeningStatsDto;
  },
};
