//! WorkManager adapter. Kotlin callbacks only push events into the channel.
use crate::{Downloader, Event, EventSender, Job, android_wire};
use jni::{
    JNIEnv, JavaVM,
    objects::{GlobalRef, JObject, JString, JValue},
    sys::{jboolean, jlong},
};
use std::{
    collections::HashMap,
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

pub struct AndroidDownloader {
    token: i64,
}
impl AndroidDownloader {
    pub fn new(events: EventSender) -> Self {
        let downloader = Self {
            token: NEXT.fetch_add(1, Ordering::Relaxed),
        };
        senders()
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(downloader.token, events);
        if let Err(error) = downloader.call(operation::ATTACH, "") {
            // The bridge installs the host before opening the Rust app. Keep
            // the sender so submit can report the error for each requested file.
            eprintln!("Android downloader attach failed: {error}");
        }
        downloader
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
                env.get_string(&result)
                    .map(Into::into)
                    .map_err(|e| e.to_string())
            }
            Err(error) => {
                let _ = env.exception_clear();
                Err(error.to_string())
            }
        }
    }
}
impl Downloader for AndroidDownloader {
    fn submit(&self, jobs: Vec<Job>) {
        if let Err(reason) = self.call(operation::SUBMIT, &android_wire::jobs(&jobs))
            && let Some(sender) = senders()
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .get(&self.token)
        {
            for job in jobs {
                let _ = sender.send(Event::Failed {
                    id: job.id,
                    reason: reason.clone(),
                });
            }
        }
    }
    fn cancel(&self, ids: &[BlobId]) {
        if let Err(error) = self.call(operation::CANCEL, &android_wire::ids(ids)) {
            eprintln!("Android downloader cancellation failed: {error}");
        }
    }
    fn active(&self) -> Vec<BlobId> {
        match self
            .call(operation::ACTIVE, "")
            .and_then(|data| android_wire::parse_ids(&data))
        {
            Ok(ids) => ids,
            Err(error) => {
                eprintln!("Android downloader query failed: {error}");
                Vec::new()
            }
        }
    }
}
impl Drop for AndroidDownloader {
    fn drop(&mut self) {
        let _ = self.call(operation::DETACH, "");
        senders()
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(&self.token);
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_expo_modules_tapedownloader_TapeDownloaderHost_nativeInstall(
    env: JNIEnv,
    object: JObject,
) {
    if let (Ok(vm), Ok(object)) = (env.get_java_vm(), env.new_global_ref(object)) {
        let _ = HOST.set(Host { vm, object });
    }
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
    let Ok(id) = env.get_string(&id) else {
        return 0;
    };
    let Ok(id) = BlobId::parse_text(&String::from(id)) else {
        return 0;
    };
    let event = match kind {
        event::FINISHED => Event::Finished(id),
        event::FAILED => {
            let Ok(reason) = env.get_string(&reason) else {
                return 0;
            };
            Event::Failed {
                id,
                reason: reason.into(),
            }
        }
        _ => return 0,
    };
    senders()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .get(&token)
        .is_some_and(|sender| sender.send(event).is_ok())
        .into()
}
