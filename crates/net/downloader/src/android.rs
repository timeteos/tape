//! WorkManager adapter. Kotlin callbacks only push events into the channel.
use crate::{Downloader, Event, EventSender, Job, android_wire};
use jni::{
    JNIEnv, JavaVM,
    objects::{GlobalRef, JObject, JString, JValue},
    sys::{jboolean, jlong},
};
use std::{
    collections::HashMap,
    panic::{AssertUnwindSafe, catch_unwind},
    sync::{
        Mutex, OnceLock,
        atomic::{AtomicI64, Ordering},
    },
};
use tape_core::ops::BlobId;

// JNI mapping is mirrored and documented in TapeDownloaderHost.kt.
mod operation {
    pub const ATTACH: i32 = 0;
    pub const SUBMIT: i32 = 1;
    pub const CANCEL: i32 = 2;
    pub const ACTIVE: i32 = 3;
    pub const DETACH: i32 = 4;
}
mod event {
    pub const FINISHED: i32 = 0;
    pub const FAILED: i32 = 1;
}
struct Host {
    vm: JavaVM,
    object: GlobalRef,
}
static HOST: OnceLock<Host> = OnceLock::new();
static EVENTS: OnceLock<Mutex<HashMap<i64, EventSender>>> = OnceLock::new();
static NEXT: AtomicI64 = AtomicI64::new(1);
fn senders() -> &'static Mutex<HashMap<i64, EventSender>> {
    EVENTS.get_or_init(Default::default)
}
fn lock_senders() -> std::sync::MutexGuard<'static, HashMap<i64, EventSender>> {
    senders().lock().unwrap_or_else(|e| e.into_inner())
}

pub struct AndroidDownloader {
    token: i64,
}
impl AndroidDownloader {
    /// Fails if the Kotlin host is not installed or cannot be attached,
    /// mirroring the Android player: `platform` falls back to the
    /// foreground desktop downloader instead of a deaf adapter.
    pub fn new(events: EventSender) -> Result<Self, String> {
        if HOST.get().is_none() {
            return Err("Android downloader host is not installed".into());
        }
        let downloader = Self {
            token: NEXT.fetch_add(1, Ordering::Relaxed),
        };
        lock_senders().insert(downloader.token, events);
        if let Err(error) = downloader.call(operation::ATTACH, "") {
            lock_senders().remove(&downloader.token);
            return Err(format!("Android downloader attach failed: {error}"));
        }
        Ok(downloader)
    }
    fn send(&self, event: Event) {
        if let Some(sender) = lock_senders().get(&self.token) {
            let _ = sender.send(event);
        }
    }
    fn call(&self, operation: i32, data: &str) -> Result<String, String> {
        let host = HOST
            .get()
            .ok_or("Android downloader host is not installed")?;
        let mut env = host.vm.attach_current_thread().map_err(|e| e.to_string())?;
        let data = env.new_string(data).map_err(|e| e.to_string())?;
        let result = env.call_method(
            host.object.as_obj(),
            "dispatch",
            "(JILjava/lang/String;)Ljava/lang/String;",
            &[
                JValue::Long(self.token),
                JValue::Int(operation),
                JValue::Object(data.as_ref()),
            ],
        );
        match result {
            Ok(value) => {
                let result = JString::from(value.l().map_err(|e| e.to_string())?);
                let text = env.get_string(&result).map_err(|e| e.to_string());
                if text.is_err() {
                    let _ = env.exception_clear();
                }
                text.map(Into::into)
            }
            Err(error) => {
                let _ = env.exception_clear();
                Err(error.to_string())
            }
        }
    }
}
impl Downloader for AndroidDownloader {
    /// Blocks until WorkManager has recorded each job (never on the main
    /// thread: Kotlin asserts that). Jobs it did not record, and a submit
    /// that never reached it, end with synthesized `Failed` events.
    fn submit(&self, jobs: Vec<Job>) {
        if jobs.is_empty() {
            return;
        }
        match self.call(operation::SUBMIT, &android_wire::jobs(&jobs)) {
            Ok(data) => match android_wire::parse_failures(&data) {
                Ok(failures) => {
                    for event in failures {
                        self.send(event);
                    }
                }
                // Kotlin answered but unreadably: the jobs may well be
                // recorded, so failing them here could race the real
                // works. Their outcomes still arrive as events.
                Err(error) => {
                    eprintln!("Android downloader submit reply unreadable: {error}");
                }
            },
            Err(reason) => {
                for event in android_wire::all_failed(&jobs, &reason) {
                    self.send(event);
                }
            }
        }
    }
    fn cancel(&self, ids: &[BlobId]) {
        if let Err(error) = self.call(operation::CANCEL, &android_wire::ids(ids)) {
            eprintln!("Android downloader cancellation failed: {error}");
            for event in android_wire::all_cancelled(ids) {
                self.send(event);
            }
        }
    }
    fn active(&self) -> Option<Vec<BlobId>> {
        match self
            .call(operation::ACTIVE, "")
            .and_then(|data| android_wire::parse_ids(&data))
        {
            Ok(ids) => Some(ids),
            Err(error) => {
                eprintln!("Android downloader query failed: {error}");
                None
            }
        }
    }
}
impl Drop for AndroidDownloader {
    fn drop(&mut self) {
        // DETACH waits for the sink to be cleared (blocking detach in
        // Kotlin), so no queued delivery can call this token afterwards.
        let _ = self.call(operation::DETACH, "");
        lock_senders().remove(&self.token);
    }
}

fn clear_pending(env: &mut JNIEnv) {
    if env.exception_check().unwrap_or(false) {
        let _ = env.exception_clear();
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_expo_modules_tapedownloader_TapeDownloaderHost_nativeInstall(
    mut env: JNIEnv,
    object: JObject,
) {
    let _ = catch_unwind(AssertUnwindSafe(|| {
        match (env.get_java_vm(), env.new_global_ref(object)) {
            (Ok(vm), Ok(object)) => {
                let _ = HOST.set(Host { vm, object });
            }
            _ => {
                clear_pending(&mut env);
                eprintln!("Android downloader host could not be installed");
            }
        }
    }));
    clear_pending(&mut env);
}
#[unsafe(no_mangle)]
pub extern "system" fn Java_expo_modules_tapedownloader_TapeDownloaderHost_nativeEvent(
    mut env: JNIEnv,
    _object: JObject,
    token: jlong,
    kind: i32,
    id: JString,
    reason: JString,
) -> jboolean {
    let delivered = catch_unwind(AssertUnwindSafe(|| {
        let id = match env.get_string(&id) {
            Ok(id) => String::from(id),
            Err(_) => {
                clear_pending(&mut env);
                return false;
            }
        };
        let Ok(id) = BlobId::parse_text(&id) else {
            return false;
        };
        let event = match kind {
            event::FINISHED => Event::Finished(id),
            event::FAILED => {
                let reason = match env.get_string(&reason) {
                    Ok(reason) => String::from(reason),
                    Err(_) => {
                        clear_pending(&mut env);
                        return false;
                    }
                };
                Event::Failed { id, reason }
            }
            _ => return false,
        };
        lock_senders()
            .get(&token)
            .is_some_and(|sender| sender.send(event).is_ok())
    }));
    clear_pending(&mut env);
    delivered.unwrap_or(false).into()
}
