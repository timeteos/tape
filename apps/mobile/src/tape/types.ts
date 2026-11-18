export type PlaybackStatusDto = "stopped" | "playing" | "paused";

export type PlayerDto = {
  trackId: string | null;
  title: string;
  artist: string;
  album: string | null;
  status: PlaybackStatusDto;
  positionMs: number;
  /** When `positionMs` was true, in ms since the Unix epoch. */
  positionAtMs: number;
  /** Whether the position moves (playing and not interrupted). */
  positionMoving: boolean;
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
  durationSeconds: number;
  downloadedBytes: number;
};

export type EmptyLibraryDto = Record<string, never>;

export type LibraryErrorDto = {
  title: string;
  message: string;
};

/** A track's audio file on this device; the desktop's vocabulary. */
export type FileStatusDto = "local" | "downloading" | "failed" | "remote" | "missing";

export type TrackSortAttributeDto = "title" | "album" | "artist" | "year" | "duration";

export type TrackRowDto = {
  id: string;
  title: string;
  album: string;
  artist: string;
  artworkPath: string | null;
  durationLabel: string;
  /** The audio file: `DownloadsDto.running` is keyed by it. */
  blob: string | null;
  file: FileStatusDto;
  /** Why its download failed, when `file` is "failed". */
  failure: string | null;
  /** The other members that reported having the file (`DeviceDto.id`). */
  reportedOn: string[];
};

/** A collection's audio files, counted per track. */
export type CollectionFilesDto = {
  tracks: number;
  local: number;
  downloading: number;
  bytes: number;
  localBytes: number;
  allHere: boolean;
  downloadState:
    | { kind: "empty" }
    | { kind: "downloading" }
    | { kind: "allHere" }
    | { kind: "partial"; missingTracks: number; missingBytes: number };
};

export type TrackDataDto = {
  totalCount: number;
  visibleStart: number;
  visibleEnd: number;
  rows: TrackRowDto[];
  sortAttribute: TrackSortAttributeDto;
  sortAscending: boolean;
};

export type AlbumSortAttributeDto = "title" | "artist" | "year";

export type AlbumRowDto = {
  albumId: string;
  albumTitle: string;
  artistName: string;
  artworkPath: string | null;
  files: CollectionFilesDto;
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
  files: CollectionFilesDto;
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

export type StatusDto = {
  lastError: string | null;
};

export type LibraryInfoDto = {
  deviceName: string;
  deviceId: string;
  libraryName: string;
  databasePath: string;
  filesPath: string;
  devices: DeviceDto[];
  invitationCode: string | null;
  devicesMessage: string | null;
};

export type DeviceDto = {
  id: string;
  name: string;
  thisDevice: boolean;
  sync: {
    progress: unknown | null;
    lastSyncedAtMs: number | null;
    canProvideFiles: boolean;
    /** "unreachable", "interrupted", "libraryNotOpen", "clockAhead" or "failed". */
    problem: string | null;
    message: string | null;
  };
};

/** The downloads, for the top bars and their overview. */
export type DownloadsDto = {
  /** Files remain, or failures not dismissed: the top bars show the button. */
  active: boolean;
  remaining: number;
  remainingBytes: number;
  done: number;
  doneBytes: number;
  running: { blob: string; title: string; received: number; size: number }[];
  failures: { blob: string; title: string; reason: string }[];
  /** Why nothing downloads any more (a full disk). */
  paused: string | null;
  /** About the last request or removal. */
  message: string | null;
};

/** What downloading a scope would fetch. */
export type DownloadPlanDto = { tracks: number; bytes: number; freeBytes: number | null };

/** What removing a scope's files would delete. */
export type RemovalPlanDto = {
  tracks: number;
  bytes: number;
  /** Files no other device reported having: deleted all the same. */
  lastCopies: number;
  /** The track playing, kept. */
  playing: string | null;
};

/** What is on this device, the largest first. */
export type StorageDto = {
  library: CollectionFilesDto;
  freeBytes: number | null;
  totalBytes: number | null;
  collections: { id: string; name: string; files: CollectionFilesDto }[];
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
  replacement: string | null;
  totalCount: number;
  visibleStart: number;
  visibleEnd: number;
  rows: TracklistEntryDto[];
};

export type TagDto = {
  description: string | null;
  imageUri: string | null;
  id: string;
  name: string;
  selected: boolean;
  files: CollectionFilesDto;
};

export type TagsDto = {
  tags: TagDto[];
  hasActiveFilter: boolean;
  /** The whole library's. */
  libraryFiles: CollectionFilesDto;
};

export type NotificationSettingsDto = {
  permission: "granted" | "notRequired" | "notDetermined" | "denied" | "unsupported" | "unknown";
  pending: boolean;
  downloadErrors: boolean;
  nowPlaying: boolean;
};

export type SearchArtistDto = {
  id: string;
  name: string;
};

export type SearchAlbumDto = {
  id: string;
  title: string;
  /** The album artist, or the artist when there is none. */
  artist: string;
  artworkPath: string | null;
};

export type SearchTrackDto = {
  id: string;
  title: string;
  artist: string;
  artistId: string;
  albumId: string;
  artworkPath: string | null;
};

/** The search palette's last answer; `query` is the text it answers. */
export type SearchDto = {
  query: string;
  artists: SearchArtistDto[];
  albums: SearchAlbumDto[];
  tracks: SearchTrackDto[];
};

export type AppDto = {
  notificationSettings: NotificationSettingsDto;
  player: PlayerDto | null;
  library: LibraryViewDto;
  tracklist: TracklistDto;
  search: SearchDto;
  tags: TagsDto;
  libraryInfo: LibraryInfoDto;
  downloads: DownloadsDto;
  status: StatusDto;
};

export type SetupDto = {
  deviceName: string;
  deviceId: string;
  status: StatusDto;
};

export type AppStateDto =
  | { state: "loading" }
  | { state: "error"; app: StatusDto }
  | { state: "setup"; app: SetupDto }
  | { state: "home"; app: AppDto };
