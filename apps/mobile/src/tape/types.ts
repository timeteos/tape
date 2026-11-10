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

export type StatusDto = {
  lastError: string | null;
};

export type LibraryInfoDto = {
  deviceName: string;
  deviceId: string;
  libraryName: string;
  databasePath: string;
  filesPath: string;
  devices: { id: string; name: string; thisDevice: boolean; sync: unknown }[];
  invitationCode: string | null;
  devicesMessage: string | null;
  downloads: { waiting: number; running: number; done: number; failed: number; message: string | null; lastError: string | null };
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
  albumId: string | null;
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
  status: StatusDto;
};

export type SetupDto = {
  deviceName: string;
  deviceId: string;
  status: StatusDto;
};

export type AppStateDto =
  | { state: "error"; app: StatusDto }
  | { state: "setup"; app: SetupDto }
  | { state: "home"; app: AppDto };
