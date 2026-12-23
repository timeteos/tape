import type {
  AlbumSortAttributeDto,
  CatalogVersion,
  LibraryGroupByDto,
  NavigationVersion,
  PlayerVersion,
  RailSideDto,
  RepeatDto,
  RouteDto,
  StackDto,
  TracklistVersion,
  TrackSortAttributeDto,
} from "tape-mobile-bridge";

export type { LibraryGroupByDto, RailSideDto, RouteDto, StackDto } from "tape-mobile-bridge";

/** A cover's files, to draw it at any size (`artworkUri` picks one). */
export type ArtworkDto = {
  /** `[edge in pixels, path]`, smallest first. */
  thumbnails: [number, string][];
  /** The cover itself, when it is on this phone. */
  original: string | null;
  /** The cover's size in pixels. */
  size: ImageSizeDto;
};

/** An image's size in pixels. */
export type ImageSizeDto = {
  width: number;
  height: number;
};

/** The last 7, 30 or 365 days, today included, or since the first listen. */
export type StatsRangeDto = "week" | "month" | "year" | "ever";

export type StatsEntryDto = {
  name: string;
  detail: string;
  /** Listens for artists/albums/tracks, seconds for buckets/devices. */
  value: number;
};

export type ListeningStatsTotalsDto = {
  seconds: number;
  listens: number;
  tracks: number;
  days: number;
  libraryTracks: number;
  buckets: StatsEntryDto[];
  artists: StatsEntryDto[];
  albums: StatsEntryDto[];
  topTracks: StatsEntryDto[];
  /** Seconds heard per track. */
  topTracksByTime: StatsEntryDto[];
  devices: StatsEntryDto[];
};

export type ListeningStatsDto = {
  range: StatsRangeDto;
  /** The ranges worth offering: a longer one once listens go back further. */
  ranges: StatsRangeDto[];
  title: string;
  /** What a bucket of `totals.buckets` is. */
  bucketing: "day" | "week" | "month";
  /** The listening time of as many days before; null for ever. */
  previousSeconds: number | null;
  previousLabel: string;
  daysInRange: number;
  totals: ListeningStatsTotalsDto;
};

export type PlaybackStatusDto = "stopped" | "playing" | "paused";

/** An artist's page: where a track's artist leads. */
export type ArtistLinkDto = {
  id: string;
  name: string;
};

export type PlayerDto = {
  version: PlayerVersion;
  trackId: string | null;
  title: string;
  artist: string;
  /** The pages of its artists, in order. */
  artists: ArtistLinkDto[];
  album: string | null;
  /** The album's page. */
  albumId: string | null;
  status: PlaybackStatusDto;
  positionMs: number;
  /** When `positionMs` was true, in ms since the Unix epoch. */
  positionAtMs: number;
  /** Whether the position moves (playing and not interrupted). */
  positionMoving: boolean;
  durationMs: number | null;
  artwork: ArtworkDto | null;
};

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

/** A track's audio file on this device; the desktop's vocabulary. */
export type FileStatusDto = "local" | "pending" | "downloading" | "failed" | "remote" | "missing";


export type TrackRowDto = {
  id: string;
  /** Its number on its album (on its disc), when tagged. */
  trackNumber: number | null;
  title: string;
  album: string;
  /** In a list, the album credit and the track's other artists; in the queue, all the artists. */
  artist: string;
  /** On album and artist pages, the track's artists ("B, A & C"), or "" when the album credit is the only one. */
  artistLine: string;
  /** The page "Go to album" opens; `null` when it has none. */
  albumId: string | null;
  /** The pages "Go to <artist>" open. */
  artists: ArtistLinkDto[];
  artwork: ArtworkDto | null;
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
  pending: number;
  bytes: number;
  localBytes: number;
  allHere: boolean;
  downloadState:
    | { kind: "empty" }
    | { kind: "pending" }
    | { kind: "downloading" }
    | { kind: "allHere" }
    | { kind: "partial"; missingTracks: number; missingBytes: number };
};

/**
 * What lies along a whole listing (ADR 0012): tick `i` stands for row
 * `i * step`, and `ticks[i]` is the text of the first sort key there, or null.
 */
export type RailDto = {
  step: number;
  ticks: (string | null)[];
};

/**
 * A row of the listing shown as a rail drag shows it (ADR 0012): what it
 * reads, nothing to act on. They follow a listing's first rows, with its rail.
 */
export type RailRowDto = {
  blob: string | null;
  /** Its index in the listing. */
  index: number;
  title: string;
  subtitle: string;
  /** A track's duration. */
  detail: string | null;
  artwork: ArtworkDto | null;
  /** Last known file status for a track; collections have none. */
  file: FileStatusDto | null;
};

export type TrackDataDto = {
  totalCount: number;
  visibleStart: number;
  visibleEnd: number;
  rows: TrackRowDto[];
  rail: RailDto;
  sort: { attribute: TrackSortAttributeDto; ascending: boolean }[];
};


export type AlbumRowDto = {
  albumId: string;
  albumTitle: string;
  artistName: string;
  year: number | null;
  artwork: ArtworkDto | null;
  files: CollectionFilesDto;
};

export type AlbumDataDto = {
  totalCount: number;
  visibleStart: number;
  visibleEnd: number;
  rows: AlbumRowDto[];
  rail: RailDto;
  sort: { attribute: AlbumSortAttributeDto; ascending: boolean }[];
};

export type AlbumDetailDto = {
  albumId: string;
  album: AlbumRowDto;
  /** The album's artist, where it has one: its credit opens their page. */
  artistId: string | null;
  year: number | null;
  /** The tracks' length together, as "1 h 13 min" or "42 min". */
  lengthLabel: string;
  tracks: TrackRowDto[];
  /** Its discs when it has several, in order; none for one disc. */
  discs: AlbumDiscDto[];
};

/** One disc of an album of several. */
export type AlbumDiscDto = {
  /** `null`: its tracks have no disc number. */
  number: number | null;
  /** Its first track, in `AlbumDetailDto.tracks`. */
  start: number;
};

export type ArtistRowDto = {
  artistId: string;
  artistName: string;
  artwork: ArtworkDto | null;
  albumCount: number;
  files: CollectionFilesDto;
};

export type ArtistDataDto = {
  totalCount: number;
  visibleStart: number;
  visibleEnd: number;
  rows: ArtistRowDto[];
  rail: RailDto;
};

export type ArtistAlbumDto = {
  album: AlbumRowDto;
  tracks: TrackRowDto[];
};

export type ArtistSectionDto = {
  albums: ArtistAlbumDto[];
  featuredAlbums: ArtistAlbumDto[];
  looseTracks: TrackRowDto[];
};

export type ArtistDetailDto = {
  artistId: string;
  artwork: ArtworkDto | null;
  artist: ArtistRowDto;
  sections: ArtistSectionDto;
};

export type LibraryDataDto =
  | ({ kind: "home" } & HomeDto)
  | ({ kind: "track" } & TrackDataDto)
  | ({ kind: "album" } & AlbumDataDto)
  | ({ kind: "artist" } & ArtistDataDto);

/** A page of a stack (`EntryDto`, ADR 0016). */
export type EntryDto = {
  id: number;
  route: RouteDto;
  /** The page's name, from what opened it, then from what the core loaded. */
  title: string;
  /** The track a search result pointed at, shown highlighted. */
  track: string | null;
};

/** Every stack, bottom entry first, and the one shown. */
export type NavigationDto = {
  stacks: Record<StackDto, EntryDto[]>;
  /** Each stack's version, sent back by `push` on it: the core drops it if the stack's pages changed since. */
  versions: Record<StackDto, NavigationVersion>;
  shown: StackDto | null;
};

/** The album or artist of the stack shown's top entry, loaded (`DetailDto`). */
export type DetailDto = {
  entry: number;
  item: ({ kind: "album" } & AlbumDetailDto) | ({ kind: "artist" } & ArtistDetailDto);
};

export type LibraryViewDto = {
  version: CatalogVersion;
  scrollKey: string | null;
  header: LibraryHeaderDto;
  /**
   * The tag selection the listing was read under. The tags are patched
   * separately: for a moment it can differ from what `TagsDto` says.
   */
  listingTags: string[] | null;
  localOnly: boolean;
  data: LibraryDataDto;
};

export type StatusDto = {
  lastError: string | null;
  /** The latest error, shown once in an alert: each has a new id, even with the same text. */
  errorNotice: { id: number; text: string } | null;
  /** The music being shared with another device, sent or received. */
  share: ShareDto | null;
};

/** The music shared. `cover`: the path of a picture, there as long as it is offered or moving. */
export type ShareOfferDto = {
  title: string;
  subtitle: string | null;
  cover: string | null;
  tracks: number;
  bytes: number;
};

/** `qr`: square rows, dark modules true, without the quiet border. */
export type ShareDto =
  | { kind: "preparing" }
  /**
   * `missing`: the tracks left out, their files not on this device. `limit`:
   * why some devices cannot receive it yet, and what to do about it.
   */
  | { kind: "inviting"; code: string; qr: boolean[][]; offer: ShareOfferDto; missing: number; limit: string | null }
  /** `direct`: a device leaves its Wi-Fi network for the other's. */
  | { kind: "connecting"; direct: boolean }
  | { kind: "preview"; sender: string; offer: ShareOfferDto }
  /** `done`: bytes, out of the offer's. */
  | { kind: "transferring"; done: number; offer: ShareOfferDto }
  /** `skipped`: the tracks that could not be exported or imported. */
  | { kind: "sent"; skipped: number }
  | { kind: "received"; skipped: number }
  | { kind: "declined" }
  /** Both devices have the same library: nothing was transferred. */
  | { kind: "sameLibrary" }
  | { kind: "failed"; reason: string };

/** A track of the Elo ranking or of a duel. */
export type RankedTrackDto = {
  id: string;
  title: string;
  artist: string;
  albumId: string;
  album: string | null;
  /** Its cover; only in a duel. */
  artwork: ArtworkDto | null;
  /** Its audio file is on this phone. */
  local: boolean;
  /** Its Elo rating; `null` until its first duel. */
  rating: number | null;
  duels: number;
  durationMs: number;
  /** Where its preview is (ms); only in a duel. It moves from there while `previewPlaying`. */
  previewMs: number;
  previewPlaying: boolean;
};

export type DuelDto = { left: RankedTrackDto; right: RankedTrackDto };

/** A duel between two tracks and the tracks ranked by Elo, read on `showRanking`. */
export type RankingDto = {
  /** Whether it was read since the library opened. */
  loaded: boolean;
  /** `null` with fewer than two tracks. */
  duel: DuelDto | null;
  /** The best-rated tracks, best first. */
  ranking: RankedTrackDto[];
  /** How many tracks have a rating. */
  rated: number;
  /** How many duels were decided. */
  duels: number;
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
  syncing: boolean;
};

/** Linux, macOS and Windows are computers. Android and iOS are phones. */
export type DevicePlatformDto = "linux" | "macOs" | "windows" | "android" | "ios";

export type DeviceDto = {
  id: string;
  name: string;
  thisDevice: boolean;
  platform: DevicePlatformDto | null;
  sync: DeviceSyncDto;
};

export type DeviceSyncDto = {
  state: SyncStateDto;
  reachability: ReachabilityDto;
  canProvideFiles: boolean;
};

/** Where syncing with a device stands (`tape_app::SyncState`). */
export type SyncStateDto =
  | { kind: "syncing" }
  /** The first sync with a device just paired, 0 to 100. */
  | { kind: "pairing"; percent: number }
  /** When the last successful sync ended, in milliseconds since the Unix epoch; null if never. */
  | { kind: "lastSynced"; atMs: number | null }
  /** The device answered, but the sync failed. */
  | { kind: "error"; message: string };

/** The dot beside a device (`tape_app::Reachability`). */
export type ReachabilityDto = "reachable" | "unreachable" | "failing";

/** The downloads, for the top bars and their overview. */
export type DownloadsDto = {
  /** Files remain (audio or covers), or failures not dismissed: the top bars show the button. */
  active: boolean;
  remaining: number;
  remainingBytes: number;
  done: number;
  doneBytes: number;
  /** Covers queued or running, and done since none remained. */
  coversRemaining: number;
  coversDone: number;
  /** Across the running audio files. */
  bytesPerSecond: number | null;
  running: { blob: string; received: number; size: number }[];
  /** The audio files downloaded last: their rows may still say `downloading`. */
  finished: string[];
  failures: { blob: string; reason: string }[];
  /** Why nothing downloads any more (a full disk). */
  paused: string | null;
  /** About the last request or removal. */
  message: string | null;
  /** The scope whose files are being deleted from this phone, as `Scope` names it. */
  removing: { kind: string; id: string } | null;
  /** "Cancel all" left automatic downloads on: they queue their tracks again after the next sync. */
  warning: string | null;
  /** Bytes still wanted after automatic downloads reached the free-space margin. */
  autoDownloadStopped: number | null;
};

/**
 * What downloading a scope would fetch; `sources`: the other devices that
 * reported having some of those files, by name.
 */
export type DownloadPlanDto = { tracks: number; bytes: number; sources: string[]; freeBytes: number | null };

/** Counts for local file removal. */
export type RemovalPlanDto = {
  scopeTracks: number;
  tracks: number;
  bytes: number;
  /** Files no other device reported having: deleted all the same. */
  lastCopies: number;
  /** Local tracks kept by automatic downloads. */
  autoKept: number;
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

export type TracklistEntryDto = {
  /** Catalog track ID. Multiple entries can have the same ID. */
  id: string;
  /** The entry's own ID, kept as it moves: no two entries share it. */
  entry: string;
  title: string;
  artist: string;
  /** For the menu's "Go to album": empty for a track the catalog no longer has. */
  album: string;
  albumId: string | null;
  /** The menu's "Go to" pages. */
  artists: ArtistLinkDto[];
  artwork: ArtworkDto | null;
  durationMs: number | null;
  file: FileStatusDto;
  /** Absolute zero-based position on the unified tracklist tape. */
  position: number;
};

export type TracklistDto = {
  version: TracklistVersion;
  replacement: string | null;
  /** Total unified tape length, including history, current, Queue and Next up. */
  totalCount: number;
  /** Half-open range of absolute tape indices in rows. */
  visibleStart: number;
  visibleEnd: number;
  rows: TracklistEntryDto[];
  /**
   * Absolute tape index of the current track, which can be outside this page.
   * Earlier entries are history; later entries are Queue followed by Next up.
   */
  head: number | null;
  /** Number of entries in Queue (`head + 1 .. head + 1 + queueLen`). */
  queueLen: number;
  /** Current repeat mode of the tracklist. */
  repeat: RepeatDto;
};

export type TagSummaryDto = {
  description: string | null;
  artwork: ArtworkDto | null;
  id: string;
  name: string;
  files: CollectionFilesDto;
};

export type TagDto = TagSummaryDto & {
  selected: boolean;
  /** Whether this device automatically downloads tracks with this tag. */
  autoDownload: boolean;
};

export type TagsDto = {
  reportedDevice: string | null;
  reported: Record<string, number>;
  tags: TagDto[];
  hasActiveFilter: boolean;
  /** The whole library's. */
  libraryFiles: CollectionFilesDto;
  /** What automatic downloads keep, a track in two kept tags counted once. */
  keptFiles: CollectionFilesDto | null;
};

/** The last loaded track's tag IDs, refreshed when the catalog changes. */
export type TrackTagsDto = {
  trackId: string | null;
  tagIds: string[];
};

export type NotificationSettingsDto = {
  permission: "granted" | "notRequired" | "notDetermined" | "denied" | "unsupported" | "unknown";
  pending: boolean;
  downloadErrors: boolean;
};

export type SearchArtistDto = {
  id: string;
  name: string;
  artwork: ArtworkDto | null;
};

export type SearchAlbumDto = {
  playableOn: string | null;
  id: string;
  title: string;
  /** The album artist, or the artist when there is none. */
  artist: string;
  year: number | null;
  artwork: ArtworkDto | null;
};

export type SearchTrackDto = {
  playableOn: string | null;
  id: string;
  title: string;
  artist: string;
  artists: ArtistLinkDto[];
  albumId: string;
  album: string | null;
  durationSeconds: number;
  artwork: ArtworkDto | null;
  /** Its audio file is on this phone: it can be queued. */
  local: boolean;
};

export type SearchResultDto =
  | ({ kind: "artist" } & SearchArtistDto)
  | ({ kind: "album" } & SearchAlbumDto)
  | ({ kind: "track" } & SearchTrackDto);

/** The search palette's last answer; `query` is the text it answers. */
export type SearchDto = {
  query: string;
  results: SearchResultDto[];
  history: SearchResultDto[];
};

export type PlayedArtistDto = {
  artistId: string;
  artistName: string;
  artwork: ArtworkDto | null;
  files: CollectionFilesDto;
};

export type PlayedItemDto =
  | { kind: "album"; album: AlbumRowDto }
  | { kind: "artist"; artist: PlayedArtistDto }
  | { kind: "tag"; tag: TagSummaryDto };

export type PlayedDto = {
  /** When playback was started, in ms since the Unix epoch. */
  atMs: number;
  item: PlayedItemDto;
};

export type DatedAlbumDto = {
  /** First import in `added`, last play in `forgotten`, in ms since the Unix epoch. */
  atMs: number;
  album: AlbumRowDto;
};

export type HomeDto = {
  played: PlayedDto[];
  added: DatedAlbumDto[];
  forgotten: DatedAlbumDto[];
  /** Most recently added to, first. */
  tags: TagSummaryDto[];
  libraryIsEmpty: boolean;
};

export type OutputVolume = { id: string; name: string; percent: number; muted: boolean };

export type AppDto = {
  remote: {
    device: string | null;
    connected: boolean;
    available: string[];
    summaries: Record<string, {
      title: string; artist: string; playing: boolean;
      session: string; outputs: OutputVolume[];
    }>;
  };
  availability: {
    device: string;
    blobs: Record<string, boolean>;
    albums: Record<string, number>;
    artists: Record<string, number>;
  } | null;
  notificationSettings: NotificationSettingsDto;
  autoDownloadLibrary: boolean;
  /** Free space automatic downloads leave, in bytes. */
  autoDownloadMarginBytes: number;
  /** Loud albums play quieter. */
  volumeNormalization: boolean;
  /** Duels draw only tracks on this phone. */
  duelLocalOnly: boolean;
  /** The phone sends the telemetry ping at startup. */
  telemetry: boolean;
  /** The theme this device chose, as the desktop's setting. */
  theme: ThemeChoiceDto;
  railSide: RailSideDto;
  player: PlayerDto | null;
  library: LibraryViewDto;
  navigation: NavigationDto;
  detail: DetailDto | null;
  /** The rail rows of `library`'s listing, in their order; none outside a listing. */
  railRows: RailRowDto[];
  tracklist: TracklistDto;
  search: SearchDto;
  tags: TagsDto;
  trackTags: TrackTagsDto;
  libraryInfo: LibraryInfoDto;
  downloads: DownloadsDto;
  /** A duel and the tracks ranked by their Elo ratings. */
  ranking: RankingDto;
  status: StatusDto;
};

export type SetupErrorDto = {
  title: string;
  detail: string;
  wrongCode: boolean;
};

export type SetupDto = {
  deviceName: string;
  deviceId: string;
  error: SetupErrorDto | null;
  activity: SetupActivityDto;
};

export type SetupActivityDto =
  | { kind: "idle" }
  | { kind: "pairing" }
  | { kind: "syncing"; received: number; toReceive: number }
  | { kind: "synced" }
  | { kind: "opening" };

export type AppStateDto =
  | { state: "loading" }
  | { state: "error"; app: StatusDto }
  | { state: "setup"; app: SetupDto }
  | { state: "home"; app: AppDto };

/** `ThemeDto`: the system's appearance, or always light or dark. */
export type ThemeChoiceDto = "system" | "light" | "dark";
