use std::future::Future;
use std::sync::{Mutex, OnceLock};
use std::time::Duration;

use tape_app::{
    AppCommand, AppView, CatalogCommand, CatalogVersion, CollectionKind, CommandView,
    DeviceCommand, DeviceSettingsChange, DownloadScope, DuelOutcome, EntryId, ExportScope,
    FileCommand, NavigationVersion, NewTagContent, NotificationCommand, OnboardingCommand, Order,
    Page, PingKind, PlaybackCommand, PlayerVersion, ShareCommand, StateView, TagCommand, TapeApp,
    TelemetryClient, TracklistVersion,
};
use tape_core::{AlbumSort, AlbumSortOrder, Placement, TagId, TrackId, TrackSort, TrackSortOrder};

use crate::dto::{
    AlbumSortAttributeDto, AppStateDto, DownloadPlanDto, ListeningStatsDto, RailSideDto,
    RemovalPlanDto, RepeatDto, RouteDto, StackDto, StatsRangeDto, StorageDto, ThemeDto,
    TrackSortAttributeDto, WidgetPlayerDto, WidgetTransport,
};
use crate::observer::{ObserverHandle, SnapshotCallback, WidgetPlayerCallback};
use crate::{MobileBridgeError, MobileBridgeResult};

/// A scope from the UI: its kind (`track`, `files` with a JSON list of blob
/// ids, `album`, `artist`, `tags` with a JSON list of tag ids, `library`) and
/// the id of what it names (none for the library).
pub fn parse_scope(kind: &str, id: String) -> MobileBridgeResult<DownloadScope> {
    Ok(match kind {
        "track" => DownloadScope::Track(id.into()),
        "files" => DownloadScope::Files(
            serde_json::from_str::<Vec<String>>(&id)
                .map_err(|error| MobileBridgeError::new(error.to_string()))?
                .iter()
                .map(|blob| tape_core::BlobId::parse_text(blob))
                .collect::<Result<_, _>>()
                .map_err(|error| MobileBridgeError::new(error.to_string()))?,
        ),
        "album" => DownloadScope::Albums(vec![id.into()]),
        "artist" => DownloadScope::Artists(vec![id.into()]),
        "tags" => DownloadScope::Tags(
            serde_json::from_str::<Vec<String>>(&id)
                .map_err(|error| MobileBridgeError::new(error.to_string()))?
                .into_iter()
                .map(TagId::from)
                .collect(),
        ),
        "library" => DownloadScope::Library,
        other => return Err(MobileBridgeError::new(format!("unknown scope: {other}"))),
    })
}

/// A collection kind named by the UI.
pub fn parse_collection_kind(kind: &str) -> MobileBridgeResult<CollectionKind> {
    Ok(match kind {
        "album" => CollectionKind::Album,
        "artist" => CollectionKind::Artist,
        "tag" => CollectionKind::Tag,
        other => {
            return Err(MobileBridgeError::new(format!(
                "unknown collection: {other}"
            )));
        }
    })
}

/// Waits for an app operation on the calling thread, which is never
/// one of the app's runtime (a native module's background thread).
fn wait<T>(read: impl Future<Output = T>) -> MobileBridgeResult<T> {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .build()
        .map_err(|error| {
            MobileBridgeError::new(format!("cannot wait for an app operation: {error}"))
        })?;
    Ok(runtime.block_on(read))
}

#[derive(serde::Deserialize)]
#[cfg_attr(test, derive(serde::Serialize, ts_rs::TS))]
#[serde(
    rename_all = "camelCase",
    rename_all_fields = "camelCase",
    tag = "kind"
)]
pub enum LibraryCommand {
    SelectPlayer {
        device: Option<String>,
    },
    PlayerPicker {
        open: bool,
    },
    SetRemoteVolume {
        device: String,
        session: String,
        output: String,
        percent: u8,
    },
    QuickPlayback {
        device: String,
        play: bool,
    },
    /// Open a page on `stack` (ADR 0016); `version` is the stack's.
    Push {
        #[cfg_attr(test, ts(type = "NavigationVersion"))]
        version: NavigationVersion,
        stack: StackDto,
        route: RouteDto,
        title: String,
        track: Option<String>,
    },
    Close {
        stack: StackDto,
        #[cfg_attr(test, ts(type = "number"))]
        entry: u64,
    },
    CloseAll {
        stack: StackDto,
    },
    ShowStack {
        stack: StackDto,
    },
    SetLocalOnly {
        local_only: bool,
    },
    SetRange {
        #[cfg_attr(test, ts(type = "CatalogVersion"))]
        version: CatalogVersion,
        start: u32,
        end: u32,
    },
    SortTracks {
        #[cfg_attr(test, ts(type = "CatalogVersion"))]
        version: CatalogVersion,
        attribute: TrackSortAttributeDto,
        ascending: bool,
    },
    SortAlbums {
        #[cfg_attr(test, ts(type = "CatalogVersion"))]
        version: CatalogVersion,
        attribute: AlbumSortAttributeDto,
        ascending: bool,
    },
    /// Pick a new duel and read the Elo ranking (`ranking`).
    ShowRanking,
    /// Duels draw only tracks on this phone, or every track (a device
    /// setting); a new duel is drawn.
    SetDuelLocalOnly {
        on: bool,
    },
    /// Play this track of the duel shown from `at` (ms), or from where it
    /// was left, or pause it if it plays. Not the main player's.
    PreviewDuelTrack {
        track: String,
        #[cfg_attr(test, ts(type = "number | null"))]
        at: Option<u64>,
    },
    /// Stop listening to the duel's tracks: the user left the duel.
    StopDuelPreview,
    /// The user decided the duel shown between `left` and `right`; a new
    /// one follows. Ignored unless that duel is still the one shown.
    DecideDuel {
        left: String,
        right: String,
        outcome: DuelOutcomeDto,
    },
    /// Invite another device to receive this music (ADR 0019); `share` in the
    /// status says where it stands.
    ShareSend {
        source: ShareSourceDto,
        id: String,
    },
    /// Connect to the sender whose code this is.
    ShareReceive {
        code: String,
    },
    /// Take the music previewed.
    ShareAccept,
    ShareDecline,
    /// Stop sharing, or clear how it ended.
    ShareClose,
}

/// What `ShareSend` sends the music of.
#[derive(Debug, Clone, Copy, serde::Deserialize)]
#[cfg_attr(test, derive(serde::Serialize, ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum ShareSourceDto {
    Track,
    Album,
    Artist,
    Tag,
}

impl ShareSourceDto {
    fn scope(self, id: String) -> ExportScope {
        match self {
            Self::Track => ExportScope::Tracks(vec![id.into()]),
            Self::Album => ExportScope::Albums(vec![id.into()]),
            Self::Artist => ExportScope::Artists(vec![id.into()]),
            Self::Tag => ExportScope::Tag(id.into()),
        }
    }
}

/// Which track of a duel the user preferred, or neither.
#[derive(Debug, Clone, Copy, serde::Deserialize)]
#[cfg_attr(test, derive(serde::Serialize, ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum DuelOutcomeDto {
    Left,
    Right,
    Draw,
}

impl From<DuelOutcomeDto> for DuelOutcome {
    fn from(value: DuelOutcomeDto) -> Self {
        match value {
            DuelOutcomeDto::Left => Self::Left,
            DuelOutcomeDto::Right => Self::Right,
            DuelOutcomeDto::Draw => Self::Draw,
        }
    }
}

#[derive(serde::Deserialize)]
#[cfg_attr(test, derive(serde::Serialize, ts_rs::TS))]
#[cfg_attr(test, ts(rename = "PlaybackCommand"))]
#[serde(
    rename_all = "camelCase",
    rename_all_fields = "camelCase",
    tag = "kind"
)]
pub enum PlaybackBridgeCommand {
    PlayView {
        #[cfg_attr(test, ts(type = "CatalogVersion"))]
        version: CatalogVersion,
        random: bool,
    },
    Seek {
        #[cfg_attr(test, ts(type = "PlayerVersion"))]
        version: PlayerVersion,
        #[cfg_attr(test, ts(type = "number"))]
        position_ms: u64,
    },
    ReadTracklistPage {
        start: Option<u32>,
    },
    ActivateTracklistEntry {
        #[cfg_attr(test, ts(type = "TracklistVersion"))]
        version: TracklistVersion,
        position: u32,
        play: bool,
    },
    MoveTracklistEntry {
        #[cfg_attr(test, ts(type = "TracklistVersion"))]
        version: TracklistVersion,
        from: u32,
        to: u32,
        queued: bool,
    },
    RemoveTracklistEntry {
        #[cfg_attr(test, ts(type = "TracklistVersion"))]
        version: TracklistVersion,
        position: u32,
    },
    SetRepeat {
        repeat: RepeatDto,
    },
}

fn track_sort(attribute: TrackSortAttributeDto) -> TrackSort {
    match attribute {
        TrackSortAttributeDto::TagOrder => TrackSort::TagOrder,
        TrackSortAttributeDto::Title => TrackSort::Title,
        TrackSortAttributeDto::Artist => TrackSort::Artist,
        TrackSortAttributeDto::TrackNumber => TrackSort::TrackNumber,
        TrackSortAttributeDto::Album => TrackSort::Album,
        TrackSortAttributeDto::Year => TrackSort::Year,
        TrackSortAttributeDto::AlbumYear => TrackSort::AlbumYear,
        TrackSortAttributeDto::Duration => TrackSort::Duration,
        TrackSortAttributeDto::Listens => TrackSort::Listens,
        TrackSortAttributeDto::Elo => TrackSort::Elo,
        TrackSortAttributeDto::Size => TrackSort::Size,
    }
}

fn album_sort(attribute: AlbumSortAttributeDto) -> AlbumSort {
    match attribute {
        AlbumSortAttributeDto::Title => AlbumSort::Title,
        AlbumSortAttributeDto::Artist => AlbumSort::Artist,
        AlbumSortAttributeDto::ArtistName => AlbumSort::ArtistName,
        AlbumSortAttributeDto::Year => AlbumSort::Year,
    }
}

fn playback_order(random: bool) -> Order {
    if random {
        Order::Random
    } else {
        Order::Canonic
    }
}

/// Wait budget for cold-started headless transport commands while the library opens.
const COLD_START_WAIT: Duration = Duration::from_secs(5);
/// Bounded wait for a widget transport command to settle in the player view.
const WIDGET_SETTLE_WAIT: Duration = Duration::from_secs(5);

pub struct MobileBridge {
    shell: TapeApp,
    observer: Mutex<Option<ObserverHandle>>,
    widget_observer: Mutex<Option<ObserverHandle>>,
    /// What the app adds to a telemetry ping, once it said
    /// ([`Self::send_startup_telemetry`]).
    telemetry: OnceLock<TelemetryClient>,
}

impl MobileBridge {
    pub fn new(shell: TapeApp) -> Self {
        Self {
            shell,
            observer: Mutex::new(None),
            widget_observer: Mutex::new(None),
            telemetry: OnceLock::new(),
        }
    }

    /// The startup telemetry ping, sent once a library is open, with what
    /// the app knows of itself, kept for [`Self::telemetry_preview`]. Only
    /// the first call sends. A phone sends no daily ping: the system stops
    /// the app often enough.
    pub fn send_startup_telemetry(&self, client: TelemetryClient) {
        if self.telemetry.set(client.clone()).is_ok() {
            self.shell.send_telemetry(PingKind::Startup, client);
        }
    }

    /// The startup ping this phone would send now, as indented JSON.
    pub fn telemetry_preview(&self) -> MobileBridgeResult<String> {
        let client = self.telemetry.get().cloned().unwrap_or_default();
        Ok(wait(self.shell.telemetry_preview(client))??)
    }

    pub fn set_telemetry(&self, on: bool) -> MobileBridgeResult<()> {
        self.dispatch_app(AppCommand::UpdateDeviceSettings(
            DeviceSettingsChange::SetTelemetry(on),
        ))
    }

    pub fn request_notification_permission(&self) -> MobileBridgeResult<()> {
        self.dispatch_app(AppCommand::Notifications(
            NotificationCommand::RequestNotificationPermission,
        ))
    }
    pub fn refresh_notification_permission(&self) -> MobileBridgeResult<()> {
        self.dispatch_app(AppCommand::Notifications(
            NotificationCommand::RefreshNotificationPermission,
        ))
    }
    pub fn set_notification_preferences(&self, download_errors: bool) -> MobileBridgeResult<()> {
        self.dispatch_app(AppCommand::UpdateDeviceSettings(
            DeviceSettingsChange::SetDownloadErrorNotifications(download_errors),
        ))
    }

    pub fn queue_source(&self, kind: String, id: String, next: bool) -> MobileBridgeResult<()> {
        let source = match kind.as_str() {
            "track" => tape_app::QueueSource::Track(id.into()),
            "artist" => tape_app::QueueSource::Artists(vec![id.into()]),
            "album" => tape_app::QueueSource::Albums(vec![id.into()]),
            "tag" => tape_app::QueueSource::Tag(id.into()),
            _ => {
                return Err(MobileBridgeError::new(
                    "queue source must be a track, album, artist or tag",
                ));
            }
        };
        self.dispatch_app(AppCommand::Playback(if next {
            PlaybackCommand::PlayNext(source)
        } else {
            PlaybackCommand::AddToQueue(source)
        }))
    }

    pub fn confirm_tracklist_replacement(
        &self,
        request_id: String,
        replace: bool,
    ) -> MobileBridgeResult<()> {
        let request_id = request_id
            .parse::<u64>()
            .map_err(|e| MobileBridgeError::new(e.to_string()))?;
        self.dispatch_app(AppCommand::Playback(
            PlaybackCommand::ConfirmTracklistReplacement {
                request_id,
                replace,
            },
        ))
    }

    pub fn snapshot(&self) -> MobileBridgeResult<AppStateDto> {
        AppStateDto::try_from(self.shell.view_state())
    }

    /// Translate a typed mobile Library command directly into a core command.
    pub fn dispatch_library(&self, command: LibraryCommand) -> MobileBridgeResult<()> {
        if let LibraryCommand::SetDuelLocalOnly { on } = command {
            return self.dispatch_app(AppCommand::UpdateDeviceSettings(
                DeviceSettingsChange::SetDuelLocalOnly(on),
            ));
        }
        use LibraryCommand::*;

        let command = match command {
            SelectPlayer { device } => return self.dispatch_app(AppCommand::SelectPlayer(device)),
            PlayerPicker { open } => return self.dispatch_app(AppCommand::PlayerPicker(open)),
            SetRemoteVolume {
                device,
                session,
                output,
                percent,
            } => {
                return self.dispatch_app(AppCommand::SetRemoteVolume {
                    device,
                    session,
                    output,
                    percent,
                });
            }
            ShareSend { source, id } => {
                return self.dispatch_share(ShareCommand::Send(source.scope(id)));
            }
            ShareReceive { code } => return self.dispatch_share(ShareCommand::Receive(code)),
            ShareAccept => return self.dispatch_share(ShareCommand::Accept),
            ShareDecline => return self.dispatch_share(ShareCommand::Decline),
            ShareClose => return self.dispatch_share(ShareCommand::Close),
            QuickPlayback { device, play } => {
                return self.dispatch_app(AppCommand::QuickPlayback { device, play });
            }
            Push {
                version,
                stack,
                route,
                title,
                track,
            } => CatalogCommand::Push {
                version,
                stack: stack.into(),
                route: route.into(),
                title,
                track: track.map(TrackId::from),
            },
            Close { stack, entry } => CatalogCommand::Close {
                stack: stack.into(),
                entry: EntryId(entry),
            },
            CloseAll { stack } => CatalogCommand::CloseAll(stack.into()),
            ShowStack { stack } => CatalogCommand::ShowStack(stack.into()),
            SetLocalOnly { local_only } => CatalogCommand::SetLocalOnly(local_only),
            SetRange {
                version,
                start,
                end,
            } if end >= start => CatalogCommand::SetRange {
                version,
                range: start as usize..end as usize,
            },
            SetRange { .. } => return Err(MobileBridgeError::new("invalid listing range")),
            SortTracks {
                version,
                attribute,
                ascending,
            } => CatalogCommand::SortTracks {
                version,
                first: TrackSortOrder::new(track_sort(attribute), ascending),
            },
            SortAlbums {
                version,
                attribute,
                ascending,
            } => CatalogCommand::SortAlbums {
                version,
                first: AlbumSortOrder::new(album_sort(attribute), ascending),
            },
            ShowRanking => CatalogCommand::ShowRanking,
            DecideDuel {
                left,
                right,
                outcome,
            } => CatalogCommand::DecideDuel {
                left: left.into(),
                right: right.into(),
                outcome: outcome.into(),
            },
            PreviewDuelTrack { track, at } => CatalogCommand::PreviewDuelTrack {
                track: track.into(),
                at,
            },
            StopDuelPreview => CatalogCommand::StopDuelPreview,
            SetDuelLocalOnly { .. } => unreachable!("dispatched as a device setting above"),
        };
        self.dispatch_app(AppCommand::Catalog(command))
    }

    /// Translate a typed, state-versioned mobile Playback command directly into a core command.
    pub fn dispatch_playback(&self, command: PlaybackBridgeCommand) -> MobileBridgeResult<()> {
        use PlaybackBridgeCommand::*;

        let command = match command {
            PlayView { version, random } => PlaybackCommand::Play {
                version,
                order: playback_order(random),
            },
            Seek {
                version,
                position_ms,
            } => PlaybackCommand::Seek {
                version,
                position_ms,
            },
            ReadTracklistPage { start } => PlaybackCommand::ReadTracklistPage {
                start: start.map(|index| index as usize),
            },
            ActivateTracklistEntry {
                version,
                position,
                play,
            } => PlaybackCommand::ActivateTracklistEntry {
                version,
                position: position as usize,
                play,
            },
            MoveTracklistEntry {
                version,
                from,
                to,
                queued,
            } => PlaybackCommand::MoveTracklistEntry {
                version,
                from: from as usize,
                to: to as usize,
                queued,
            },
            RemoveTracklistEntry { version, position } => PlaybackCommand::RemoveTracklistEntry {
                version,
                position: position as usize,
            },
            SetRepeat { repeat } => PlaybackCommand::SetRepeat(repeat.into()),
        };
        self.dispatch_app(AppCommand::Playback(command))
    }

    /// Create a tag with its first content in one command: `content_kind`
    /// (`track` or `album`) and the id of what it names, both or neither.
    pub fn create_tag(
        &self,
        name: String,
        content_kind: Option<String>,
        content_id: Option<String>,
    ) -> MobileBridgeResult<()> {
        let with = match (content_kind.as_deref(), content_id) {
            (None, None) => None,
            (Some("track"), Some(id)) => Some(NewTagContent::Track(id.into())),
            (Some("album"), Some(id)) => Some(NewTagContent::Album(id.into())),
            (kind, id) => {
                return Err(MobileBridgeError::new(format!(
                    "invalid new tag content: kind {kind:?}, id {id:?}"
                )));
            }
        };
        self.dispatch_app(AppCommand::Tags(TagCommand::CreateTag { name, with }))
    }

    pub fn rename_tag(&self, tag_id: String, name: String) -> MobileBridgeResult<()> {
        self.dispatch_app(AppCommand::Tags(TagCommand::RenameTag {
            tag_id: tag_id.into(),
            name,
        }))
    }

    pub fn delete_tag(&self, tag_id: String) -> MobileBridgeResult<()> {
        self.dispatch_app(AppCommand::Tags(TagCommand::DeleteTag {
            tag_id: tag_id.into(),
        }))
    }

    pub fn set_tag_description(
        &self,
        tag_id: String,
        description: Option<String>,
    ) -> MobileBridgeResult<()> {
        self.dispatch_app(AppCommand::Tags(TagCommand::SetDescription {
            tag_id: tag_id.into(),
            description,
        }))
    }

    pub fn load_track_tags(&self, track_id: String) -> MobileBridgeResult<()> {
        self.dispatch_app(AppCommand::Tags(TagCommand::LoadTrackTags(track_id.into())))
    }

    pub fn toggle_track_tag(&self, track_id: String, tag_id: String) -> MobileBridgeResult<()> {
        self.dispatch_app(AppCommand::Tags(TagCommand::ToggleTrackTag {
            track_id: track_id.into(),
            tag_id: tag_id.into(),
        }))
    }

    /// The picture at `path` becomes the tag's (the app keeps its own copy).
    pub fn set_tag_image(&self, tag_id: String, path: String) -> MobileBridgeResult<()> {
        self.dispatch_app(AppCommand::Tags(TagCommand::SetImage {
            tag_id: tag_id.into(),
            image: Some(std::path::PathBuf::from(path)),
        }))
    }

    /// A new generated picture, as the path of a PNG file: not yet any tag's.
    pub fn generate_picture(&self) -> MobileBridgeResult<String> {
        let path = wait(self.shell.generate_picture())??;
        Ok(path.to_string_lossy().into_owned())
    }

    pub fn add_albums_to_tag(
        &self,
        tag_id: String,
        album_ids: Vec<String>,
    ) -> MobileBridgeResult<()> {
        self.dispatch_app(AppCommand::Tags(TagCommand::AddAlbumsToTag {
            tag_id: tag_id.into(),
            album_ids: album_ids.into_iter().map(Into::into).collect(),
        }))
    }

    pub fn add_artists_to_tag(
        &self,
        tag_id: String,
        artist_ids: Vec<String>,
    ) -> MobileBridgeResult<()> {
        self.dispatch_app(AppCommand::Tags(TagCommand::AddArtistsToTag {
            tag_id: tag_id.into(),
            artist_ids: artist_ids.into_iter().map(Into::into).collect(),
        }))
    }

    pub fn remove_tracks_from_tag(
        &self,
        tag_id: String,
        track_ids: Vec<String>,
    ) -> MobileBridgeResult<()> {
        self.dispatch_app(AppCommand::Tags(TagCommand::RemoveTracksFromTag {
            tag_id: tag_id.into(),
            track_ids: track_ids.into_iter().map(TrackId::from).collect(),
        }))
    }

    pub fn add_tracks_to_tag(
        &self,
        tag_id: String,
        track_ids: Vec<String>,
    ) -> MobileBridgeResult<()> {
        self.dispatch_app(AppCommand::Tags(TagCommand::AddTracksToTag {
            tag_id: tag_id.into(),
            track_ids: track_ids.into_iter().map(TrackId::from).collect(),
        }))
    }

    pub fn move_tracks_in_tag(
        &self,
        tag_id: String,
        track_ids: Vec<String>,
        side: &str,
        anchor_track_id: String,
    ) -> MobileBridgeResult<()> {
        let placement = match side {
            "before" => Placement::Before(anchor_track_id.into()),
            "after" => Placement::After(anchor_track_id.into()),
            other => {
                return Err(MobileBridgeError::new(format!(
                    "unknown placement: {other}"
                )));
            }
        };
        self.dispatch_app(AppCommand::Tags(TagCommand::MoveTracks {
            tag_id: tag_id.into(),
            track_ids: track_ids.into_iter().map(TrackId::from).collect(),
            placement,
        }))
    }

    /// Search the library: the answer comes back in the snapshot's `search`,
    /// with the text it answers (the desktop palette's command).
    pub fn search(&self, text: impl Into<String>) -> MobileBridgeResult<()> {
        self.dispatch_app(AppCommand::Catalog(CatalogCommand::SearchPalette(
            text.into(),
        )))
    }

    /// Record a clicked search item (`"artist"`, `"album"`, or `"track"`) in
    /// this device's search history.
    pub fn record_search_history(
        &self,
        kind: &str,
        id: impl Into<String>,
    ) -> MobileBridgeResult<()> {
        let id = id.into();
        let item = match kind {
            "artist" => tape_app::SearchItem::Artist(id.into()),
            "album" => tape_app::SearchItem::Album(id.into()),
            "track" => tape_app::SearchItem::Track(id.into()),
            other => {
                return Err(MobileBridgeError::new(format!(
                    "unknown search item kind: {other}"
                )));
            }
        };
        self.dispatch_app(AppCommand::Catalog(CatalogCommand::RecordSearchHistory(
            item,
        )))
    }

    /// Forget this device's search history.
    pub fn clear_search_history(&self) -> MobileBridgeResult<()> {
        self.dispatch_app(AppCommand::Catalog(CatalogCommand::ClearSearchHistory))
    }

    /// Onboarding: join a library shown on another device, with its code.
    /// The mobile app has no onboarding screens to show while the first sync
    /// goes on: they are finished first, and the library opens when that sync
    /// is done.
    pub fn join_library(&self, code: impl Into<String>) -> MobileBridgeResult<()> {
        self.dispatch_onboarding(OnboardingCommand::Finish)?;
        self.dispatch_onboarding(OnboardingCommand::JoinLibrary { code: code.into() })
    }

    /// Onboarding: create a library; it opens as soon as it is made.
    pub fn create_library(&self, name: impl Into<String>) -> MobileBridgeResult<()> {
        self.dispatch_onboarding(OnboardingCommand::CreateLibrary { name: name.into() })
    }

    pub fn leave_library(&self) -> MobileBridgeResult<()> {
        self.dispatch_app(AppCommand::LeaveLibrary)
    }

    pub fn refresh_device_name(&self) -> MobileBridgeResult<()> {
        self.dispatch_app(AppCommand::Devices(DeviceCommand::RefreshDeviceName))
    }

    /// The app came to the foreground or left it: serve other devices only then.
    pub fn set_foreground(&self, foreground: bool) -> MobileBridgeResult<()> {
        wait(self.shell.set_foreground(foreground))
    }

    pub fn sync_now(&self) -> MobileBridgeResult<()> {
        self.dispatch_app(AppCommand::Devices(DeviceCommand::SyncNow))
    }

    pub fn invite_device(&self) -> MobileBridgeResult<()> {
        self.dispatch_app(AppCommand::Devices(DeviceCommand::InviteDevice))
    }

    pub fn cancel_invitation(&self) -> MobileBridgeResult<()> {
        self.dispatch_app(AppCommand::Devices(DeviceCommand::CancelInvitation))
    }

    pub fn remove_device(&self, device_id: String) -> MobileBridgeResult<()> {
        self.dispatch_app(AppCommand::Devices(DeviceCommand::RemoveDevice {
            device_id,
        }))
    }

    /// A tapped track plays now, inserted right after the current one, as a
    /// desktop click does: the tracklist and the queue stay.
    pub fn play_track(&self, track_id: impl Into<String>) -> MobileBridgeResult<()> {
        self.dispatch_app(AppCommand::Playback(PlaybackCommand::PlayTrackNow(
            track_id.into().into(),
        )))
    }

    pub fn play_collection(&self, kind: &str, id: String, random: bool) -> MobileBridgeResult<()> {
        let order = playback_order(random);
        let command = match parse_collection_kind(kind)? {
            CollectionKind::Album => PlaybackCommand::PlayCollection(Page::Album(id.into()), order),
            CollectionKind::Artist => {
                PlaybackCommand::PlayCollection(Page::Artist(id.into()), order)
            }
            CollectionKind::Tag => PlaybackCommand::PlayTag(id.into(), order),
        };
        self.dispatch_app(AppCommand::Playback(command))
    }

    /// Download what the scope lacks; refused when it does not fit (the UI
    /// asks `plan_download` first, to say so).
    pub fn download(&self, scope: DownloadScope) -> MobileBridgeResult<()> {
        self.dispatch_app(AppCommand::Files(FileCommand::Download(scope)))
    }

    pub fn set_auto_download_library(&self, keep: bool) -> MobileBridgeResult<()> {
        self.dispatch_app(AppCommand::Files(FileCommand::SetAutoDownloadLibrary {
            keep,
        }))
    }

    pub fn set_auto_download_tag(&self, tag_id: String, keep: bool) -> MobileBridgeResult<()> {
        self.dispatch_app(AppCommand::Files(FileCommand::SetAutoDownloadTag {
            tag: tag_id.into(),
            keep,
        }))
    }

    /// Choose the theme: `"system"`, `"light"` or `"dark"`.
    pub fn set_theme(&self, theme: &str) -> MobileBridgeResult<()> {
        let theme: ThemeDto = serde_json::from_value(serde_json::Value::from(theme))
            .map_err(|_| MobileBridgeError::new(format!("unknown theme: {theme}")))?;
        self.dispatch_app(AppCommand::UpdateDeviceSettings(
            DeviceSettingsChange::SetTheme(theme.into()),
        ))
    }

    /// Choose the scrollbar side: `"left"` or `"right"`.
    pub fn set_rail_side(&self, side: &str) -> MobileBridgeResult<()> {
        let side: RailSideDto = serde_json::from_value(serde_json::Value::from(side))
            .map_err(|_| MobileBridgeError::new(format!("unknown scrollbar side: {side}")))?;
        self.dispatch_app(AppCommand::UpdateDeviceSettings(
            DeviceSettingsChange::SetRailSide(side.into()),
        ))
    }

    pub fn set_volume_normalization(&self, on: bool) -> MobileBridgeResult<()> {
        self.dispatch_app(AppCommand::UpdateDeviceSettings(
            DeviceSettingsChange::SetVolumeNormalization(on),
        ))
    }

    pub fn set_auto_download_margin(&self, bytes: u64) -> MobileBridgeResult<()> {
        self.dispatch_app(AppCommand::UpdateDeviceSettings(
            DeviceSettingsChange::SetAutoDownloadMargin(bytes),
        ))
    }

    pub fn cancel_downloads(&self, scope: DownloadScope) -> MobileBridgeResult<()> {
        self.dispatch_app(AppCommand::Files(FileCommand::CancelDownloads(scope)))
    }

    pub fn cancel_all_downloads(&self) -> MobileBridgeResult<()> {
        self.dispatch_app(AppCommand::Files(FileCommand::CancelAllDownloads))
    }

    /// The user saw the failures (the downloads' overview closed).
    pub fn clear_download_failures(&self) -> MobileBridgeResult<()> {
        self.dispatch_app(AppCommand::Files(FileCommand::ClearDownloadFailures))
    }

    /// Delete the scope's audio files from this device; the outcome is the
    /// downloads' message, or the status' last error.
    pub fn delete_files(&self, scope: DownloadScope) -> MobileBridgeResult<()> {
        self.dispatch_app(AppCommand::Files(FileCommand::DeleteFiles(scope)))
    }

    pub fn delete_tracks(&self, scope: DownloadScope) -> MobileBridgeResult<()> {
        self.dispatch_app(AppCommand::Catalog(CatalogCommand::DeleteTracks(scope)))
    }

    pub fn plan_download(&self, scope: DownloadScope) -> MobileBridgeResult<DownloadPlanDto> {
        Ok(wait(self.shell.plan_download(scope))??.into())
    }

    pub fn plan_removal(&self, scope: DownloadScope) -> MobileBridgeResult<RemovalPlanDto> {
        Ok(wait(self.shell.plan_removal(scope))??.into())
    }

    pub fn storage(&self, kind: CollectionKind) -> MobileBridgeResult<StorageDto> {
        Ok(wait(self.shell.storage(kind))??.into())
    }

    pub fn listening_stats(&self, range: StatsRangeDto) -> MobileBridgeResult<ListeningStatsDto> {
        Ok(wait(self.shell.listening_stats(range.into()))??.into())
    }

    pub fn next_track(&self) -> MobileBridgeResult<()> {
        self.dispatch_app_when_ready(AppCommand::Playback(PlaybackCommand::Skip))
    }
    pub fn previous_track(&self) -> MobileBridgeResult<()> {
        self.dispatch_app_when_ready(AppCommand::Playback(PlaybackCommand::Previous))
    }

    pub fn toggle_playback(&self) -> MobileBridgeResult<()> {
        self.dispatch_app_when_ready(AppCommand::Playback(PlaybackCommand::TogglePlayback))
    }

    /// Dispatches an explicit widget transport command once the library is ready
    /// and waits (bounded) for the resulting player view update before returning.
    pub fn widget_transport(
        &self,
        action: WidgetTransport,
    ) -> MobileBridgeResult<Option<WidgetPlayerDto>> {
        let app = self.app_command_view_when_ready()?;
        let mut updates = app.views.player.updates.clone();
        let before = updates.borrow_and_update().clone();
        let command = match action {
            WidgetTransport::Play => PlaybackCommand::Resume,
            WidgetTransport::Pause => PlaybackCommand::Pause,
            WidgetTransport::Next => PlaybackCommand::Skip,
            WidgetTransport::Previous => PlaybackCommand::Previous,
        };
        app.commands.dispatch(AppCommand::LocalPlayback(command))?;
        let already_settled = match (&before, action) {
            // `None` means the initial player view has not been published yet;
            // wait for it and for the dispatched command to take effect.
            (None, _) => false,
            (Some(player), WidgetTransport::Play) => {
                player.track_id.is_none() || player.position.moving
            }
            (Some(player), WidgetTransport::Pause) => !player.position.moving,
            (Some(player), WidgetTransport::Next | WidgetTransport::Previous) => {
                player.track_id.is_none()
            }
        };
        if already_settled {
            return Ok(WidgetPlayerDto::from_view(before.as_ref()));
        }
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_time()
            .build()
            .map_err(|error| {
                crate::MobileBridgeError::new(format!("cannot wait for widget transport: {error}"))
            })?;
        let settled = runtime.block_on(async move {
            let mut initial_seen = before.is_some();
            let mut current = before;
            let _ = tokio::time::timeout(WIDGET_SETTLE_WAIT, async {
                loop {
                    if updates.changed().await.is_err() {
                        break;
                    }
                    current = updates.borrow_and_update().clone();
                    let done = match (&current, action) {
                        (None, _) => false,
                        (Some(player), WidgetTransport::Play) => {
                            player.track_id.is_none() || player.position.moving
                        }
                        (Some(player), WidgetTransport::Pause) => !player.position.moving,
                        (Some(player), WidgetTransport::Next | WidgetTransport::Previous) => {
                            if player.track_id.is_none() {
                                true
                            } else if !initial_seen {
                                initial_seen = true;
                                false
                            } else {
                                true
                            }
                        }
                    };
                    if done {
                        break;
                    }
                }
            })
            .await;
            current
        });
        Ok(WidgetPlayerDto::from_view(settled.as_ref()))
    }

    pub fn clear_queue(&self) -> MobileBridgeResult<()> {
        self.dispatch_app(AppCommand::Playback(PlaybackCommand::ClearQueue))
    }

    pub fn clear_tracklist(&self) -> MobileBridgeResult<()> {
        self.dispatch_app(AppCommand::Playback(PlaybackCommand::ClearTracklist))
    }

    /// Push the state to `callback` as it changes (see `crate::observer`):
    /// the whole state first.
    pub fn start_observing(&self, callback: SnapshotCallback) {
        self.stop_observing();
        let handle = crate::observer::start(self.shell.clone(), callback);
        *self.observer.lock().unwrap_or_else(|e| e.into_inner()) = Some(handle);
    }

    pub fn stop_observing(&self) {
        let mut slot = self.observer.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(handle) = slot.take() {
            handle.stop();
        }
    }

    /// Push compact player updates for the OS widget; stays active without JS.
    pub fn start_observing_widget_player(&self, callback: WidgetPlayerCallback) {
        let mut slot = self
            .widget_observer
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        if let Some(previous) = slot.take() {
            previous.stop();
        }
        *slot = Some(crate::observer::start_widget_player(
            self.shell.clone(),
            callback,
        ));
    }

    fn dispatch_share(&self, command: ShareCommand) -> MobileBridgeResult<()> {
        self.dispatch_app(AppCommand::Share(command))
    }

    fn dispatch_app(&self, command: AppCommand) -> MobileBridgeResult<()> {
        self.app_command_view()?.commands.dispatch(command)?;
        Ok(())
    }

    fn dispatch_app_when_ready(&self, command: AppCommand) -> MobileBridgeResult<()> {
        self.app_command_view_when_ready()?
            .commands
            .dispatch(command)?;
        Ok(())
    }

    fn app_command_view_when_ready(&self) -> MobileBridgeResult<CommandView<AppCommand, AppView>> {
        match self.shell.view_state() {
            StateView::App(app) => return Ok(app),
            StateView::Loading => {}
            _ => {
                return Err(crate::MobileBridgeError::new(
                    "app commands are not available in the active mode",
                ));
            }
        }
        let shell = self.shell.clone();
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_time()
            .build()
            .map_err(|error| {
                crate::MobileBridgeError::new(format!("cannot wait for app readiness: {error}"))
            })?;
        runtime.block_on(async move {
            let mut session = shell.watch_session();
            let _ = tokio::time::timeout(COLD_START_WAIT, async {
                loop {
                    session.borrow_and_update();
                    if !matches!(shell.view_state(), StateView::Loading) {
                        break;
                    }
                    if session.changed().await.is_err() {
                        break;
                    }
                }
            })
            .await;
        });
        self.app_command_view()
    }

    fn dispatch_onboarding(&self, command: OnboardingCommand) -> MobileBridgeResult<()> {
        match self.shell.view_state() {
            StateView::Onboarding(onboarding) => {
                onboarding.commands.dispatch(command)?;
                Ok(())
            }
            _ => Err(crate::MobileBridgeError::new(
                "setup commands are not available in the active mode",
            )),
        }
    }

    fn app_command_view(&self) -> MobileBridgeResult<CommandView<AppCommand, AppView>> {
        match self.shell.view_state() {
            StateView::App(app) => Ok(app),
            _ => Err(crate::MobileBridgeError::new(
                "app commands are not available in the active mode",
            )),
        }
    }
}

#[cfg(test)]
mod tests;
