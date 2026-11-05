import type { AppStateDto } from "./types";
import * as bridge from "tape-mobile-bridge";

export const tapeMobileClient = {
  ...bridge,
  async getSnapshot(): Promise<AppStateDto> {
    return JSON.parse(await bridge.getSnapshotJson()) as AppStateDto;
  },
};
