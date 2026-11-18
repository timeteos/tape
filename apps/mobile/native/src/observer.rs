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
    AppView, CatalogViewModel, DeviceSettings, DownloadsViewModel, LibraryInfoViewModel,
    PlayerViewModel, SearchPaletteViewModel, StateView, StatusViewModel, TagsViewModel, TapeApp,
    TracklistViewModel,
};
use tokio::sync::watch;

use crate::dto::{
    AppStateDto, DownloadsDto, LibraryInfoDto, LibraryViewDto, NotificationSettingsDto, PlayerDto,
    SearchDto, StatusDto, TagsDto, TracklistDto,
};

/// Called with each message, a JSON text.
pub type SnapshotCallback = Arc<dyn Fn(String) + Send + Sync>;

/// Changes this close together go in one message.
const COALESCE: Duration = Duration::from_millis(16);
/// How often a stop is noticed while nothing changes.
const STOP_CHECK: Duration = Duration::from_millis(250);

pub struct ObserverHandle {
    stop: Arc<AtomicBool>,
}

impl ObserverHandle {
    pub fn stop(&self) {
        self.stop.store(true, Ordering::Relaxed);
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
    ObserverHandle { stop }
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
            let message = match &mut views {
                Views::App(app) => app.patch(&mut sent),
                // Onboarding's state is small: sent whole.
                Views::Onboarding(status) => {
                    status.borrow_and_update();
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
    Onboarding(watch::Receiver<StatusViewModel>),
    App(Box<AppViews>),
}

struct AppViews {
    catalog: watch::Receiver<CatalogViewModel>,
    player: watch::Receiver<Option<PlayerViewModel>>,
    tracklist: watch::Receiver<TracklistViewModel>,
    status: watch::Receiver<StatusViewModel>,
    settings: watch::Receiver<DeviceSettings>,
    library_info: watch::Receiver<LibraryInfoViewModel>,
    downloads: watch::Receiver<DownloadsViewModel>,
    tags: watch::Receiver<TagsViewModel>,
    search: watch::Receiver<SearchPaletteViewModel>,
}

impl Views {
    fn of(state: &StateView) -> Self {
        match state {
            StateView::Loading | StateView::Error(_) => Self::None,
            StateView::Onboarding(onboarding) => {
                Self::Onboarding(onboarding.views.status.updates.clone())
            }
            StateView::App(app) => Self::App(Box::new(AppViews::of(&app.views))),
        }
    }

    /// Until a view changes. The receivers are not marked as seen: the
    /// patch reads what changed.
    async fn changed(&self) {
        match self {
            Self::None => std::future::pending().await,
            Self::Onboarding(status) => wait(status).await,
            Self::App(app) => tokio::select! {
                () = wait(&app.catalog) => {}
                () = wait(&app.player) => {}
                () = wait(&app.tracklist) => {}
                () = wait(&app.status) => {}
                () = wait(&app.settings) => {}
                () = wait(&app.library_info) => {}
                () = wait(&app.downloads) => {}
                () = wait(&app.tags) => {}
                () = wait(&app.search) => {}
            },
        }
    }
}

impl AppViews {
    fn of(views: &AppView) -> Self {
        Self {
            catalog: views.catalog.updates.clone(),
            player: views.player.updates.clone(),
            tracklist: views.tracklist.updates.clone(),
            status: views.status.updates.clone(),
            settings: views.settings.updates.clone(),
            library_info: views.library_info.updates.clone(),
            downloads: views.downloads.updates.clone(),
            tags: views.tags.updates.clone(),
            search: views.search_palette.updates.clone(),
        }
    }

    /// The fields of the views that changed, if their value did.
    fn patch(&mut self, sent: &mut Sent) -> Option<String> {
        let mut fields = HashMap::new();
        if let Some(catalog) = take(&mut self.catalog) {
            fields.insert("library", json(LibraryViewDto::try_from(catalog)));
        }
        if let Some(player) = take(&mut self.player) {
            fields.insert("player", json(Ok(player.map(PlayerDto::from))));
        }
        if let Some(tracklist) = take(&mut self.tracklist) {
            fields.insert("tracklist", json(TracklistDto::try_from(tracklist)));
        }
        let status = take(&mut self.status);
        if status.is_some() || self.settings.has_changed().unwrap_or(false) {
            let dto = NotificationSettingsDto::new(
                status.as_ref().unwrap_or(&self.status.borrow()),
                self.settings.borrow_and_update().notifications,
            );
            fields.insert("notificationSettings", json(Ok(dto)));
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
        if let Some(tags) = take(&mut self.tags) {
            fields.insert("tags", json(Ok(TagsDto::from(tags))));
        }
        if let Some(search) = take(&mut self.search) {
            fields.insert("search", json(Ok(SearchDto::from(search))));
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
