//! Pushes the app's state to the UI as it changes, so that the UI never asks
//! for it again: the whole state (`AppStateDto`) when the session changes,
//! then, in a library, only the `AppDto` fields whose value changed, as
//! `{"patch": {field: value}}`. A view published again identical is left
//! out: the downloads' progress (four times a second at most) sends the
//! downloads alone, never the track rows.

use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use serde::Serialize;
use serde_json::{Map, Value};
use tape_app::{
    AppView, CatalogVersion, CatalogViewModel, Detail, DeviceSettings, DownloadsViewModel,
    JoiningViewModel, LibraryInfoViewModel, ListingRail, ListingTotals, Navigation,
    PlayerViewModel, RankingViewModel, SearchPaletteViewModel, StateView, StatusViewModel,
    TagsViewModel, TapeApp, TrackTagsViewModel, TracklistViewModel,
};
use tape_core::LibraryId;
use tokio::sync::watch;

use crate::dto::{
    AppStateDto, DetailDto, DownloadsDto, LibraryInfoDto, LibraryViewDto, NavigationDto,
    NotificationSettingsDto, PlayerDto, RailDto, RailRowDto, RailSideDto, RankingDto, SearchDto,
    StatusDto, TagsDto, ThemeDto, TrackTagsDto, TracklistDto, WidgetPlayerDto,
};

/// Called with each message, a JSON text.
pub type SnapshotCallback = Arc<dyn Fn(String) + Send + Sync>;
/// Called with the widget's compact player state whenever it changes.
pub type WidgetPlayerCallback = Arc<dyn Fn(Option<WidgetPlayerDto>) + Send + Sync>;

/// Changes this close together go in one message.
const COALESCE: Duration = Duration::from_millis(16);
/// How often a stop is noticed while nothing changes.
const STOP_CHECK: Duration = Duration::from_millis(250);

pub struct ObserverHandle {
    stop: Arc<AtomicBool>,
    cancel: Option<watch::Sender<bool>>,
}

impl ObserverHandle {
    pub fn stop(&self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(cancel) = &self.cancel {
            let _ = cancel.send(true);
        }
    }
}

pub fn start(shell: TapeApp, callback: SnapshotCallback) -> ObserverHandle {
    let stop = Arc::new(AtomicBool::new(false));
    let stopped = Arc::clone(&stop);
    std::thread::Builder::new()
        .name("snapshot-observer".into())
        .spawn(move || {
            match tokio::runtime::Builder::new_current_thread()
                .enable_time()
                .build()
            {
                Ok(runtime) => runtime.block_on(observe(shell, stopped, callback)),
                Err(error) => log::error!("cannot start the observer: {error}"),
            }
            log::info!("observer thread exiting");
        })
        .expect("failed to spawn observer thread");
    ObserverHandle { stop, cancel: None }
}

pub fn start_widget_player(shell: TapeApp, callback: WidgetPlayerCallback) -> ObserverHandle {
    let stop = Arc::new(AtomicBool::new(false));
    let (cancel_tx, cancel_rx) = watch::channel(false);
    std::thread::Builder::new()
        .name("widget-player-observer".into())
        .spawn(move || {
            match tokio::runtime::Builder::new_current_thread().build() {
                Ok(runtime) => runtime.block_on(observe_widget_player(shell, cancel_rx, callback)),
                Err(error) => log::error!("cannot start the widget observer: {error}"),
            }
            log::info!("widget observer thread exiting");
        })
        .expect("failed to spawn widget observer thread");
    ObserverHandle {
        stop,
        cancel: Some(cancel_tx),
    }
}

async fn observe_widget_player(
    shell: TapeApp,
    mut cancel: watch::Receiver<bool>,
    callback: WidgetPlayerCallback,
) {
    let mut session = shell.watch_session();
    let mut last_sent: Option<Option<WidgetPlayerDto>> = None;
    let mut emit = |next: Option<WidgetPlayerDto>| {
        if last_sent.as_ref() != Some(&next) {
            last_sent = Some(next.clone());
            callback(next);
        }
    };
    while !*cancel.borrow() {
        session.borrow_and_update();
        let mut player_updates = match shell.view_state() {
            StateView::Loading => None,
            StateView::Onboarding(_) | StateView::Error(_) => {
                emit(None);
                None
            }
            StateView::App(app) => {
                let mut rx = app.views.player.updates.clone();
                let current = rx.borrow_and_update().clone();
                emit(WidgetPlayerDto::from_view(current.as_ref()));
                Some(rx)
            }
        };
        loop {
            tokio::select! {
                _ = cancel.changed() => {
                    if *cancel.borrow() {
                        return;
                    }
                }
                changed = session.changed() => {
                    if changed.is_err() {
                        return;
                    }
                    break;
                }
                changed = async {
                    match player_updates.as_mut() {
                        Some(rx) => rx.changed().await,
                        None => std::future::pending().await,
                    }
                } => {
                    if changed.is_err() {
                        break;
                    }
                    if let Some(rx) = player_updates.as_mut() {
                        let current = rx.borrow_and_update().clone();
                        emit(WidgetPlayerDto::from_view(current.as_ref()));
                    }
                }
            }
        }
    }
}

async fn observe(shell: TapeApp, stop: Arc<AtomicBool>, callback: SnapshotCallback) {
    let stopped = || stop.load(Ordering::Relaxed);
    let mut session = shell.watch_session();
    while !stopped() {
        session.borrow_and_update();
        let state = shell.view_state();
        let mut views = Views::of(&state);
        let mut sent = Sent::default();
        if let Some(full) = full_state(state, &mut sent) {
            callback(full);
        }
        loop {
            tokio::select! {
                changed = session.changed() => {
                    if changed.is_err() {
                        return;
                    }
                    break;
                }
                () = views.changed() => {}
                () = tokio::time::sleep(STOP_CHECK) => {
                    if stopped() {
                        return;
                    }
                    continue;
                }
            }
            tokio::time::sleep(COALESCE).await;
            if stopped() {
                return;
            }
            // A new session: the outer loop sends its whole state. A message
            // built from it here would be sent twice.
            if session.has_changed().unwrap_or(true) {
                break;
            }
            let message = match &mut views {
                Views::App(app) => app.patch(&mut sent),
                // Onboarding's state is small: sent whole.
                Views::Onboarding { status, joining } => {
                    status.borrow_and_update();
                    joining.borrow_and_update();
                    full_state(shell.view_state(), &mut sent)
                }
                Views::None => None,
            };
            if let Some(message) = message {
                callback(message);
            }
        }
    }
}

/// The whole state, remembering each field sent.
fn full_state(state: StateView, sent: &mut Sent) -> Option<String> {
    let full = match AppStateDto::try_from(state) {
        Ok(full) => full,
        Err(error) => {
            log::warn!("cannot convert the state: {error}");
            return None;
        }
    };
    let value = serde_json::to_value(&full).ok()?;
    sent.0.clear();
    if let AppStateDto::Home(_) = full
        && let Some(Value::Object(app)) = value.get("app")
    {
        sent.0.extend(app.clone());
    }
    Some(value.to_string())
}

/// The value last sent of each `AppDto` field.
#[derive(Default)]
struct Sent(Map<String, Value>);

impl Sent {
    /// `{"patch": …}` of the fields whose value differs from the one sent.
    fn patch(&mut self, fields: HashMap<&'static str, Option<Value>>) -> Option<String> {
        let mut patch = Map::new();
        for (field, value) in fields {
            let Some(value) = value else { continue };
            if self.0.get(field) != Some(&value) {
                self.0.insert(field.to_owned(), value.clone());
                patch.insert(field.to_owned(), value);
            }
        }
        (!patch.is_empty()).then(|| serde_json::json!({ "patch": patch }).to_string())
    }
}

enum Views {
    /// Loading, or an error: nothing changes until the session does.
    None,
    Onboarding {
        status: watch::Receiver<StatusViewModel>,
        joining: watch::Receiver<JoiningViewModel>,
    },
    App(Box<AppViews>),
}

/// Identity of the last serialized `LibraryViewDto` excluding `rail` and
/// `rail_rows`, so rail-only updates never re-encode the listing's rows.
enum CatalogRowsRef {
    Home,
    Tracks {
        version: CatalogVersion,
        local_only: bool,
        total_count: usize,
        totals: ListingTotals,
        visible_range: std::ops::Range<usize>,
        rows: Arc<[tape_app::TrackRowViewModel]>,
    },
    Albums {
        version: CatalogVersion,
        local_only: bool,
        total_count: usize,
        totals: ListingTotals,
        visible_range: std::ops::Range<usize>,
        rows: Arc<[tape_app::AlbumRowViewModel]>,
    },
    Artists {
        version: CatalogVersion,
        local_only: bool,
        total_count: usize,
        totals: ListingTotals,
        visible_range: std::ops::Range<usize>,
        rows: Arc<[tape_app::ArtistRowViewModel]>,
    },
}

impl CatalogRowsRef {
    fn of(view: &CatalogViewModel, local_only: bool) -> Self {
        match view {
            CatalogViewModel::Home(_) => Self::Home,
            CatalogViewModel::Tracks(v) => Self::Tracks {
                version: v.window.metadata.version,
                local_only,
                total_count: v.window.metadata.total_count,
                totals: v.window.metadata.totals,
                visible_range: v.window.metadata.visible_range.clone(),
                rows: Arc::clone(&v.window.rows),
            },
            CatalogViewModel::Albums(v) => Self::Albums {
                version: v.window.metadata.version,
                local_only,
                total_count: v.window.metadata.total_count,
                totals: v.window.metadata.totals,
                visible_range: v.window.metadata.visible_range.clone(),
                rows: Arc::clone(&v.window.rows),
            },
            CatalogViewModel::Artists(v) => Self::Artists {
                version: v.window.metadata.version,
                local_only,
                total_count: v.window.metadata.total_count,
                totals: v.window.metadata.totals,
                visible_range: v.window.metadata.visible_range.clone(),
                rows: Arc::clone(&v.window.rows),
            },
        }
    }

    fn same(&self, other: &Self) -> bool {
        match (self, other) {
            (
                Self::Tracks {
                    version: va,
                    local_only: la,
                    total_count: ca,
                    totals: ta,
                    visible_range: ra,
                    rows: sa,
                },
                Self::Tracks {
                    version: vb,
                    local_only: lb,
                    total_count: cb,
                    totals: tb,
                    visible_range: rb,
                    rows: sb,
                },
            ) => va == vb && la == lb && ca == cb && ta == tb && ra == rb && Arc::ptr_eq(sa, sb),
            (
                Self::Albums {
                    version: va,
                    local_only: la,
                    total_count: ca,
                    totals: ta,
                    visible_range: ra,
                    rows: sa,
                },
                Self::Albums {
                    version: vb,
                    local_only: lb,
                    total_count: cb,
                    totals: tb,
                    visible_range: rb,
                    rows: sb,
                },
            ) => va == vb && la == lb && ca == cb && ta == tb && ra == rb && Arc::ptr_eq(sa, sb),
            (
                Self::Artists {
                    version: va,
                    local_only: la,
                    total_count: ca,
                    totals: ta,
                    visible_range: ra,
                    rows: sa,
                },
                Self::Artists {
                    version: vb,
                    local_only: lb,
                    total_count: cb,
                    totals: tb,
                    visible_range: rb,
                    rows: sb,
                },
            ) => va == vb && la == lb && ca == cb && ta == tb && ra == rb && Arc::ptr_eq(sa, sb),
            _ => false,
        }
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct LibraryRailPatch {
    version: CatalogVersion,
    rail: RailDto,
}

enum RailRowsRef {
    Empty,
    Tracks(Arc<[tape_app::RailRow<tape_app::TrackRowViewModel>]>),
    Albums(Arc<[tape_app::RailRow<tape_app::AlbumRowViewModel>]>),
    Artists(Arc<[tape_app::RailRow<tape_app::ArtistRowViewModel>]>),
}

impl RailRowsRef {
    fn of(view: &CatalogViewModel) -> Self {
        match view {
            CatalogViewModel::Tracks(v) if !v.window.rail_rows.is_empty() => {
                Self::Tracks(Arc::clone(&v.window.rail_rows))
            }
            CatalogViewModel::Albums(v) if !v.window.rail_rows.is_empty() => {
                Self::Albums(Arc::clone(&v.window.rail_rows))
            }
            CatalogViewModel::Artists(v) if !v.window.rail_rows.is_empty() => {
                Self::Artists(Arc::clone(&v.window.rail_rows))
            }
            _ => Self::Empty,
        }
    }

    fn same(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Empty, Self::Empty) => true,
            (Self::Tracks(a), Self::Tracks(b)) => Arc::ptr_eq(a, b),
            (Self::Albums(a), Self::Albums(b)) => Arc::ptr_eq(a, b),
            (Self::Artists(a), Self::Artists(b)) => Arc::ptr_eq(a, b),
            _ => false,
        }
    }
}

struct AppViews {
    last_remote_queue: Option<TracklistViewModel>,
    remote: watch::Receiver<tape_app::RemoteView>,
    library_id: LibraryId,
    catalog: watch::Receiver<CatalogViewModel>,
    last_rows: CatalogRowsRef,
    last_rail: Option<ListingRail>,
    last_rail_rows: RailRowsRef,
    navigation: watch::Receiver<Navigation>,
    detail: watch::Receiver<Option<Detail>>,
    player: watch::Receiver<Option<PlayerViewModel>>,
    tracklist: watch::Receiver<TracklistViewModel>,
    status: watch::Receiver<StatusViewModel>,
    settings: watch::Receiver<DeviceSettings>,
    library_info: watch::Receiver<LibraryInfoViewModel>,
    downloads: watch::Receiver<DownloadsViewModel>,
    tags: watch::Receiver<TagsViewModel>,
    track_tags: watch::Receiver<TrackTagsViewModel>,
    search: watch::Receiver<SearchPaletteViewModel>,
    ranking: watch::Receiver<RankingViewModel>,
}

impl Views {
    fn of(state: &StateView) -> Self {
        match state {
            StateView::Loading | StateView::Error(_) => Self::None,
            StateView::Onboarding(onboarding) => Self::Onboarding {
                status: onboarding.views.status.updates.clone(),
                joining: onboarding.views.joining.updates.clone(),
            },
            StateView::App(app) => Self::App(Box::new(AppViews::of(&app.views))),
        }
    }

    /// Until a view changes. The receivers are not marked as seen: the
    /// patch reads what changed.
    async fn changed(&self) {
        match self {
            Self::None => std::future::pending().await,
            Self::Onboarding { status, joining } => tokio::select! {
                () = wait(status) => {}
                () = wait(joining) => {}
            },
            Self::App(app) => tokio::select! {
                () = wait(&app.catalog) => {}
                () = wait(&app.navigation) => {}
                () = wait(&app.detail) => {}
                () = wait(&app.remote) => {}
                () = wait(&app.player) => {}
                () = wait(&app.tracklist) => {}
                () = wait(&app.status) => {}
                () = wait(&app.settings) => {}
                () = wait(&app.library_info) => {}
                () = wait(&app.downloads) => {}
                () = wait(&app.tags) => {}
                () = wait(&app.track_tags) => {}
                () = wait(&app.search) => {}
                () = wait(&app.ranking) => {}
            },
        }
    }
}

impl AppViews {
    fn of(views: &AppView) -> Self {
        Self {
            library_id: views.library_info.view.library_id.clone(),
            catalog: views.catalog.updates.clone(),
            last_rows: CatalogRowsRef::of(&views.catalog.view, views.tags.view.local_only),
            last_rail: views.catalog.view.listing().map(|m| m.rail.clone()),
            last_rail_rows: RailRowsRef::of(&views.catalog.view),
            navigation: views.navigation.updates.clone(),
            detail: views.detail.updates.clone(),
            last_remote_queue: views
                .remote
                .view
                .status
                .device
                .as_ref()
                .map(|_| views.remote.view.tracklist.clone()),
            remote: views.remote.updates.clone(),
            player: views.player.updates.clone(),
            tracklist: views.tracklist.updates.clone(),
            status: views.status.updates.clone(),
            settings: views.settings.updates.clone(),
            library_info: views.library_info.updates.clone(),
            downloads: views.downloads.updates.clone(),
            tags: views.tags.updates.clone(),
            track_tags: views.track_tags.updates.clone(),
            search: views.search_palette.updates.clone(),
            ranking: views.ranking.updates.clone(),
        }
    }

    /// The fields of the views that changed, if their value did.
    fn patch(&mut self, sent: &mut Sent) -> Option<String> {
        let mut fields = HashMap::new();
        let tags = take(&mut self.tags);
        let catalog = take(&mut self.catalog).or_else(|| {
            // Outside listings the saved local-only setting comes from the tags view.
            tags.as_ref()?;
            let catalog = self.catalog.borrow();
            catalog.listing().is_none().then(|| catalog.clone())
        });
        if let Some(catalog) = catalog {
            fields.insert(
                "availability",
                json(Ok(crate::dto::app::AvailabilityDto::of(&catalog))),
            );
            let local_only = tags
                .as_ref()
                .map_or_else(|| self.tags.borrow().local_only, |tags| tags.local_only);
            // Skip DTO conversion and JSON encoding while paging keeps the same Arc.
            let next_rail_rows = RailRowsRef::of(&catalog);
            if !self.last_rail_rows.same(&next_rail_rows)
                && let Some(value) = json(RailRowDto::of(&catalog))
            {
                self.last_rail_rows = next_rail_rows;
                fields.insert("railRows", Some(value));
            }
            let next_rows = CatalogRowsRef::of(&catalog, local_only);
            let next_rail = catalog.listing().map(|m| m.rail.clone());
            if !self.last_rows.same(&next_rows) {
                self.last_rows = next_rows;
                self.last_rail = next_rail;
                sent.0.remove("libraryRail");
                fields.insert("library", json(LibraryViewDto::new(catalog, local_only)));
            } else if self.last_rail != next_rail
                && let Some(rail) = next_rail.as_ref()
            {
                let version = catalog.version();
                let patch =
                    json(RailDto::try_from(rail).map(|rail| LibraryRailPatch { version, rail }));
                self.last_rail = next_rail;
                fields.insert("libraryRail", patch);
            }
        }
        if let Some(navigation) = take(&mut self.navigation) {
            fields.insert("navigation", json(Ok(NavigationDto::from(navigation))));
        }
        if let Some(detail) = take(&mut self.detail) {
            fields.insert("detail", json(detail.map(DetailDto::try_from).transpose()));
        }
        let player = take(&mut self.player);
        let queue = take(&mut self.tracklist);
        if let Some(remote) = take(&mut self.remote) {
            let selected = remote.status.device.is_some();
            fields.insert("remote", json(Ok(remote.status)));
            let p = if selected {
                remote.player
            } else {
                self.player.borrow().clone()
            };
            fields.insert("player", json(Ok(p.map(PlayerDto::from))));
            // Position samples and picker summaries share the remote node.
            // Avoid converting an unchanged page into JSON on every tick.
            if selected {
                if self.last_remote_queue.as_ref() != Some(&remote.tracklist) {
                    self.last_remote_queue = Some(remote.tracklist.clone());
                    fields.insert("tracklist", json(TracklistDto::try_from(remote.tracklist)));
                }
            } else if self.last_remote_queue.take().is_some() || queue.is_some() {
                fields.insert(
                    "tracklist",
                    json(TracklistDto::try_from(self.tracklist.borrow().clone())),
                );
            }
        } else if self.remote.borrow().status.device.is_none() {
            if let Some(player) = player {
                fields.insert("player", json(Ok(player.map(PlayerDto::from))));
            }
            if let Some(queue) = queue {
                fields.insert("tracklist", json(TracklistDto::try_from(queue)));
            }
        }
        let status = take(&mut self.status);
        let settings = take(&mut self.settings);
        if status.is_some() || settings.is_some() {
            let dto = NotificationSettingsDto::new(
                status.as_ref().unwrap_or(&self.status.borrow()),
                settings
                    .as_ref()
                    .unwrap_or(&self.settings.borrow())
                    .notifications,
            );
            fields.insert("notificationSettings", json(Ok(dto)));
        }
        if let Some(settings) = &settings {
            fields.insert(
                "autoDownloadLibrary",
                json(Ok(
                    settings.auto_downloads.get(&self.library_id)
                        == Some(&tape_app::AutoDownload::All),
                )),
            );
            fields.insert(
                "autoDownloadMarginBytes",
                json(Ok(settings.auto_download_margin_bytes)),
            );
            fields.insert(
                "volumeNormalization",
                json(Ok(settings.volume_normalization)),
            );
            fields.insert("duelLocalOnly", json(Ok(settings.duel_local_only)));
            fields.insert("telemetry", json(Ok(settings.telemetry)));
            fields.insert("theme", json(Ok(ThemeDto::from(settings.theme))));
            fields.insert("railSide", json(Ok(RailSideDto::from(settings.rail_side))));
        }
        if let Some(status) = status {
            fields.insert("status", json(Ok(StatusDto::from(status))));
        }
        if let Some(info) = take(&mut self.library_info) {
            fields.insert("libraryInfo", json(LibraryInfoDto::try_from(info)));
        }
        if let Some(downloads) = take(&mut self.downloads) {
            fields.insert("downloads", json(Ok(DownloadsDto::from(downloads))));
        }
        if tags.is_some() || settings.is_some() {
            let tags = tags.unwrap_or_else(|| self.tags.borrow().clone());
            let dto = TagsDto::new(
                tags,
                settings
                    .as_ref()
                    .unwrap_or(&self.settings.borrow())
                    .auto_downloads
                    .get(&self.library_id),
            );
            fields.insert("tags", json(Ok(dto)));
        }
        if let Some(track_tags) = take(&mut self.track_tags) {
            fields.insert("trackTags", json(Ok(TrackTagsDto::from(track_tags))));
        }
        if let Some(search) = take(&mut self.search) {
            fields.insert("search", json(Ok(SearchDto::from(search))));
        }
        if let Some(ranking) = take(&mut self.ranking) {
            fields.insert("ranking", json(Ok(RankingDto::from(ranking))));
        }
        sent.patch(fields)
    }
}

/// The view, if it changed since it was last taken.
fn take<T: Clone>(receiver: &mut watch::Receiver<T>) -> Option<T> {
    receiver
        .has_changed()
        .unwrap_or(false)
        .then(|| receiver.borrow_and_update().clone())
}

fn json<T: Serialize>(dto: crate::MobileBridgeResult<T>) -> Option<Value> {
    let converted = dto
        .map_err(|error| error.to_string())
        .and_then(|dto| serde_json::to_value(dto).map_err(|error| error.to_string()));
    converted
        .inspect_err(|error| log::warn!("cannot convert a view: {error}"))
        .ok()
}

/// Until `receiver` changes, on a copy: the receiver itself is not marked as
/// seen. A view whose sender is gone never changes again.
async fn wait<T>(receiver: &watch::Receiver<T>) {
    let mut copy = receiver.clone();
    if copy.changed().await.is_err() {
        std::future::pending::<()>().await;
    }
}
