mod care;
mod catalog;
mod listening_stats;
pub use listening_stats::{ListeningStatsViewModel, StatsBucketing, StatsRange};
pub use tape_catalog::{SearchItem, StatsEntry};
mod ranking;
pub use ranking::{
    Duel, DuelOutcome, RANKING_ROWS, RankedTrackViewModel, RankingViewModel, WAVEFORM_BARS,
};
mod commands;
mod controller;
mod device;
mod devices;
mod error;
mod files;
mod home;
mod metadata;
mod navigation;
mod notifications;
#[cfg(feature = "online-lookup")]
pub use metadata::{
    ARTIST_IMAGE_SOURCES, AlbumYearCandidate, ArtistImageFillEvent, ArtistImageFillSummary,
    COVER_SOURCES, CoverCandidate, CoverSearchEvent, CoverSearchSummary, CoverSource, ReleaseTrack,
    ReleaseTracklist, TrackOrderAssignment, TrackOrderCandidate, TrackOrderResolution,
    match_release_tracklist, resolve_tracklist_candidates,
};
pub use metadata::{
    ArtistImageDetails, ArtistText, CareReport, CoverDetails, EditResult, Finding, FindingKind,
    Fix, FixInput, MIN_COVER_SIDE, Track, TrackDetails, TrackEdit, TrackField, TrackValue,
};
mod playback;
mod projection;
mod remote;
pub use remote::{OutputVolume, RemoteStatus, RemoteView, VolumeControl};
mod runtime;
mod settings;
mod state;
mod store;
mod tape;
mod telemetry;
pub use telemetry::{PingKind, TELEMETRY_ENABLED, TelemetryClient};
#[cfg(test)]
mod tests;
mod version;
mod view_models;

pub use commands::{
    AppCommand, ArtistImageSlot, CatalogCommand, DeviceCommand, DownloadScope, ExportScope,
    FileCommand, GroupBy, ImportCommand, NewTagContent, NotificationCommand, OnboardingCommand,
    Order, Page, PlaybackCommand, QueueSource, RequestType, TagCommand, TagSelection,
};
pub use devices::replication::CatalogLog;
pub use error::{AppError, AppResult, ErrorNotice};
pub use files::availability::{CollectionAvailability, CollectionState};
pub use files::importer::{
    ExportArtist, ExportLayout, ExportPhase, ExportPlaylist, ExportProgress, ExportReport,
    ExportTags, ExportTrack, ImportError, ImportPlan, Importer, Playlist, Prepared, PreparedFile,
    Source,
};
pub use files::sharing::{ShareCommand, ShareOffer, ShareView};
pub use navigation::{Entry, EntryId, Navigation, Route, StackId};
pub use runtime::{CommandSender, CommandView, ViewNode};
pub use settings::{
    AutoDownload, DeviceSettings, DeviceSettingsChange, NotificationPreferences, RailSide,
    RowDensity, TextSize, ThemeChoice, TrackColumn, TrackColumns,
};
pub use state::app::AppView;
pub use state::onboarding::OnboardingView;
pub use store::library_storage::{ArtworkImageFormat, ArtworkThumbnailSpec, LibraryStorageService};
pub use store::{CreateLibraryInput, Library, LibraryInfo};
pub use tape::{
    PlayerFactory, Session, StateView, TapeApp, TapeAppConfig, TapeAppServices, TapeMode,
};
pub use version::{
    Catalog, CatalogVersion, NavigationVersion, Player, PlayerVersion, Stacks, Tracklist,
    TracklistVersion, Version,
};
pub use view_models::*;

pub use tape_core::ops::DevicePlatform;
pub use tape_device_name::{DeviceNameProvider, SystemDeviceName};

pub use tape_notifications::{Notifications, Permission as NotificationPermission};
pub use tape_player::Repeat;
