import type { AppStateDto, DownloadPlanDto, RemovalPlanDto, StorageDto } from "./types";
import * as bridge from "tape-mobile-bridge";

/** What a download or a removal is about: a kind and an id ("" for the library). */
export type Scope = {
  kind: "track" | "file" | "album" | "artist" | "tag" | "library";
  id: string;
};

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
};
