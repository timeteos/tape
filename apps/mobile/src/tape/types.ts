export type PlaybackStatusDto = "stopped" | "playing" | "paused";

export type PlayerDto = {
  trackId: string | null;
  title: string;
  artist: string;
  album: string | null;
  status: PlaybackStatusDto;
  positionMs: number;
  durationMs: number | null;
  artworkPath: string | null;
};

export type LibraryGroupByDto = "track" | "album" | "artist";

export type LibraryGroupOptionDto = {
  kind: LibraryGroupByDto;
  selected: boolean;
  label: string;
};

export type LibraryHeaderDto = {
  groups: LibraryGroupOptionDto[];
};

export type EmptyLibraryDto = Record<string, never>;

export type LibraryErrorDto = {
  title: string;
  message: string;
};

export type TrackAvailabilityDto =
  | "readyLocal"
  | "downloading"
  | "remoteOnly"
  | "missing";

export type TrackSortAttributeDto = "title" | "album" | "artist" | "duration";

export type TrackRowDto = {
  id: string;
  title: string;
  album: string;
  artist: string;
  durationLabel: string;
  discNumber: number | null;
  trackNumber: number | null;
  availability: TrackAvailabilityDto;
  tags: string[];
  isSelected: boolean;
  isCurrent: boolean;
};

export type TrackDataDto = {
  totalCount: number;
  visibleStart: number;
  visibleEnd: number;
  rows: TrackRowDto[];
  sortAttribute: TrackSortAttributeDto;
  sortAscending: boolean;
};

export type AlbumSortAttributeDto = "name" | "artist";

export type AlbumDownloadStatusDto =
  | "downloaded"
  | "downloading"
  | "partial"
  | "notDownloaded"
  | "empty";

export type AlbumRowDto = {
  albumId: string | null;
  albumTitle: string;
  artistName: string;
  artworkPath: string | null;
  trackCount: number;
  trackIds: string[];
  downloadStatus: AlbumDownloadStatusDto;
};

export type AlbumDataDto = {
  totalCount: number;
  visibleStart: number;
  visibleEnd: number;
  rows: AlbumRowDto[];
  sortAttribute: AlbumSortAttributeDto;
  sortAscending: boolean;
};

export type AlbumDetailDto = {
  albumId: string | null;
  album: AlbumRowDto | null;
  tracks: TrackRowDto[];
};

export type ArtistRowDto = {
  artistId: string;
  artistName: string;
  albumCount: number;
  trackCount: number;
};

export type ArtistDataDto = {
  totalCount: number;
  visibleStart: number;
  visibleEnd: number;
  rows: ArtistRowDto[];
};

export type ArtistAlbumDto = {
  album: AlbumRowDto;
  tracks: TrackRowDto[];
};

export type ArtistSectionDto = {
  albums: ArtistAlbumDto[];
  looseTracks: TrackRowDto[];
};

export type ArtistDetailDto = {
  artistId: string | null;
  artist: ArtistRowDto | null;
  sections: ArtistSectionDto;
};

export type LibraryDataDto =
  | ({ kind: "empty" } & EmptyLibraryDto)
  | ({ kind: "error" } & LibraryErrorDto)
  | ({ kind: "track" } & TrackDataDto)
  | ({ kind: "album" } & AlbumDataDto)
  | ({ kind: "albumDetail" } & AlbumDetailDto)
  | ({ kind: "artist" } & ArtistDataDto)
  | ({ kind: "artistDetail" } & ArtistDetailDto);

export type LibraryViewDto = {
  header: LibraryHeaderDto;
  selectedTrackId: string | null;
  data: LibraryDataDto;
};

export type SearchBarDto = {
  query: string;
};

export type StatusDto = {
  lastError: string | null;
};

export type LibraryInfoDto = {
  deviceName: string;
  deviceId: string;
  libraryName: string;
  isMainNode: boolean;
  localStorageBytes: number;
  databasePath: string;
  filesPath: string;
};

export type TracklistEntryKindDto =
  | "current"
  | "history"
  | "manual"
  | "generated";
export type TracklistPositionAtDto = "history" | "added" | "generated";

export type TracklistPositionDto = {
  at: TracklistPositionAtDto;
  index: number;
};

export type TracklistEntryDto = {
  id: string;
  title: string;
  artist: string;
  kind: TracklistEntryKindDto;
  position: TracklistPositionDto | null;
};

export type TracklistDto = {
  totalCount: number;
  visibleStart: number;
  visibleEnd: number;
  rows: TracklistEntryDto[];
};

export type ConnectLibraryPhaseDto =
  | "idle"
  | "scanning"
  | "peerFound"
  | "pairing"
  | "syncing"
  | "connected"
  | "failed";

export type DiscoveredPeerDto = {
  nodeId: string;
  deviceName: string;
  address: string;
};

export type ConnectLibraryDto = {
  phase: ConnectLibraryPhaseDto;
  peer: DiscoveredPeerDto | null;
  codeLen: number;
  message: string | null;
};

export type AllowConnectPhaseDto =
  | "idle"
  | "advertising"
  | "awaitingCode"
  | "connecting"
  | "connected"
  | "expired"
  | "failed";

export type PeerStatusDto =
  | "available"
  | "offline"
  | "pairing"
  | "syncing"
  | "error";

export type PeerDto = {
  peerId: string;
  nodeId: string;
  deviceName: string;
  status: PeerStatusDto;
  lastSeenUnixMs: number | null;
  lastSyncStartedAtUnixMs: number | null;
  lastSyncFinishedAtUnixMs: number | null;
  lastError: string | null;
};

export type AllowConnectDto = {
  phase: AllowConnectPhaseDto;
  code: string | null;
  expiresAtUnixMs: number | null;
  connectedPeer: PeerDto | null;
  message: string | null;
};

export type ReplicationTaskKindDto =
  | "discover"
  | "pair"
  | "syncMetadata"
  | "downloadTracks"
  | "probeStatus";

export type ReplicationTaskStateDto = "running" | "completed" | "failed";

export type ReplicationProgressDto = {
  completed: number;
  total: number | null;
};

export type ReplicationTaskDto = {
  id: string;
  kind: ReplicationTaskKindDto;
  state: ReplicationTaskStateDto;
  peerId: string | null;
  progress: ReplicationProgressDto | null;
  message: string | null;
};

export type ReplicationViewDto = {
  connect: ConnectLibraryDto;
  allowConnect: AllowConnectDto;
  peers: PeerDto[];
  activeTasks: ReplicationTaskDto[];
  lastError: string | null;
};

export type TagDto = {
  id: string;
  name: string;
  lastUsed: number;
  trackCount: number;
  selected: boolean;
};

export type TagsDto = {
  tags: TagDto[];
  hasActiveFilter: boolean;
};

export type AppDto = {
  player: PlayerDto | null;
  library: LibraryViewDto;
  tracklist: TracklistDto;
  search: SearchBarDto;
  tags: TagsDto;
  libraryInfo: LibraryInfoDto;
};

export type SetupDto = {
  deviceName: string;
  deviceId: string;
  replication: ReplicationViewDto;
};

export type AppStateDto =
  | { state: "error"; app: StatusDto }
  | { state: "setup"; app: SetupDto }
  | { state: "home"; app: AppDto };
