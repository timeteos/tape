import type { AppDto, LibraryGroupByDto, StartupStateDto } from "./types";
import * as TapeMobileBridge from "tape-mobile-bridge";

export interface TapeMobileClient {
  getSnapshot(): Promise<StartupStateDto>;
  setSearchQuery(query: string): Promise<void>;
  setLibraryGroupBy(groupBy: LibraryGroupByDto): Promise<void>;
  setLibraryTrackVisibleRange(start: number, end: number): Promise<void>;
  setSelectedTags(selectedTagIds: string[] | null): Promise<void>;
  refreshLibrary(): Promise<void>;
  selectTrack(trackId: string): Promise<void>;
  playTrack(trackId: string): Promise<void>;
  activateTrackFromView(trackId: string, shuffling: boolean): Promise<void>;
  togglePlayback(): Promise<void>;
  seekPlayback(positionMs: number): Promise<void>;
  downloadTrack(trackId: string): Promise<void>;
  startLibraryDiscovery(): Promise<void>;
  submitPairingCode(code: string): Promise<void>;
}

export class UnimplementedTapeMobileClient implements TapeMobileClient {
  async getSnapshot(): Promise<StartupStateDto> {
    throw new Error("Tape mobile bridge is not connected yet");
  }

  async setSearchQuery(_query: string): Promise<void> {
    throw new Error("Tape mobile bridge is not connected yet");
  }

  async setLibraryGroupBy(_groupBy: LibraryGroupByDto): Promise<void> {
    throw new Error("Tape mobile bridge is not connected yet");
  }

  async setLibraryTrackVisibleRange(
    _start: number,
    _end: number,
  ): Promise<void> {
    throw new Error("Tape mobile bridge is not connected yet");
  }

  async setSelectedTags(_selectedTagIds: string[] | null): Promise<void> {
    throw new Error("Tape mobile bridge is not connected yet");
  }

  async refreshLibrary(): Promise<void> {
    throw new Error("Tape mobile bridge is not connected yet");
  }

  async selectTrack(_trackId: string): Promise<void> {
    throw new Error("Tape mobile bridge is not connected yet");
  }

  async playTrack(_trackId: string): Promise<void> {
    throw new Error("Tape mobile bridge is not connected yet");
  }

  async activateTrackFromView(
    _trackId: string,
    _shuffling: boolean,
  ): Promise<void> {
    throw new Error("Tape mobile bridge is not connected yet");
  }

  async togglePlayback(): Promise<void> {
    throw new Error("Tape mobile bridge is not connected yet");
  }

  async seekPlayback(_positionMs: number): Promise<void> {
    throw new Error("Tape mobile bridge is not connected yet");
  }

  async downloadTrack(_trackId: string): Promise<void> {
    throw new Error("Tape mobile bridge is not connected yet");
  }

  async startLibraryDiscovery(): Promise<void> {
    throw new Error("Tape mobile bridge is not connected yet");
  }

  async submitPairingCode(_code: string): Promise<void> {
    throw new Error("Tape mobile bridge is not connected yet");
  }
}

class NativeTapeMobileClient implements TapeMobileClient {
  async getSnapshot(): Promise<StartupStateDto> {
    const json = await TapeMobileBridge.getSnapshotJson();
    return JSON.parse(json) as StartupStateDto;
  }

  async setSearchQuery(query: string): Promise<void> {
    await TapeMobileBridge.setSearchQuery(query);
  }

  async setLibraryGroupBy(groupBy: LibraryGroupByDto): Promise<void> {
    await TapeMobileBridge.setLibraryGroupBy(groupBy);
  }

  async setLibraryTrackVisibleRange(start: number, end: number): Promise<void> {
    await TapeMobileBridge.setLibraryTrackVisibleRange(start, end);
  }

  async setSelectedTags(selectedTagIds: string[] | null): Promise<void> {
    await TapeMobileBridge.setSelectedTags(selectedTagIds);
  }

  async refreshLibrary(): Promise<void> {
    await TapeMobileBridge.refreshLibrary();
  }

  async selectTrack(trackId: string): Promise<void> {
    await TapeMobileBridge.selectTrack(trackId);
  }

  async playTrack(trackId: string): Promise<void> {
    await TapeMobileBridge.playTrack(trackId);
  }

  async activateTrackFromView(
    trackId: string,
    shuffling: boolean,
  ): Promise<void> {
    await TapeMobileBridge.activateTrackFromView(trackId, shuffling);
  }

  async togglePlayback(): Promise<void> {
    await TapeMobileBridge.togglePlayback();
  }

  async seekPlayback(positionMs: number): Promise<void> {
    await TapeMobileBridge.seekPlayback(positionMs);
  }

  async downloadTrack(trackId: string): Promise<void> {
    await TapeMobileBridge.downloadTrack(trackId);
  }

  async startLibraryDiscovery(): Promise<void> {
    await TapeMobileBridge.startLibraryDiscovery();
  }

  async submitPairingCode(code: string): Promise<void> {
    await TapeMobileBridge.submitPairingCode(code);
  }
}

export const tapeMobileClient: TapeMobileClient = new NativeTapeMobileClient();
