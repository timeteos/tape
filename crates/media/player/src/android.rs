//! Asynchronous JNI handle. Only the event registry owns senders: service
//! release removes them even while Playback still holds an AndroidPlayer.
use crate::{Command, Player, PlayerEvent, PlayerEvents, Window};
use jni::{
    JNIEnv, JavaVM,
    objects::{GlobalRef, JObject, JString, JValue},
    sys::jlong,
};
use std::{
    collections::HashMap,
    sync::{
        Mutex, OnceLock,
        atomic::{AtomicI64, Ordering},
    },
};

// JNI mapping is mirrored and documented in TapePlayerHost.kt (JniProtocol).
mod event {
    pub const WINDOW: i32 = 0;
    pub const STARTED: i32 = 1;
    pub const ENDED: i32 = 2;
    pub const FAILED: i32 = 3;
    pub const COMMAND: i32 = 4;
    pub const INTERRUPTED: i32 = 5;
    pub const CLOSED: i32 = 9;
}
mod operation {
    pub const CREATE: i32 = 0;
    pub const WINDOW: i32 = 1;
    pub const PLAY: i32 = 2;
    pub const PAUSE: i32 = 3;
    pub const SEEK: i32 = 4;
    pub const STOP: i32 = 5;
    pub const RELEASE: i32 = 6;
}
mod transport {
    pub const PLAY: i64 = 0;
    pub const PAUSE: i64 = 1;
    pub const NEXT: i64 = 2;
    pub const PREVIOUS: i64 = 3;
    pub const SEEK: i64 = 4;
    pub const STOP: i64 = 5;
}

struct Host {
    vm: JavaVM,
    object: GlobalRef,
}
static HOST: OnceLock<Host> = OnceLock::new();
static EVENTS: OnceLock<Mutex<HashMap<i64, PlayerEvents>>> = OnceLock::new();
static NEXT: AtomicI64 = AtomicI64::new(1);
fn events() -> &'static Mutex<HashMap<i64, PlayerEvents>> {
    EVENTS.get_or_init(Default::default)
}
fn close(token: i64) {
    events()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .remove(&token);
}

pub struct AndroidPlayer {
    token: i64,
}
impl AndroidPlayer {
    pub fn new(sender: PlayerEvents) -> Result<Self, String> {
        if HOST.get().is_none() {
            return Err("Android player host is not installed".into());
        }
        let player = Self {
            token: NEXT.fetch_add(1, Ordering::Relaxed),
        };
        events()
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(player.token, sender);
        player.call(operation::CREATE, "", 0)?;
        Ok(player)
    }
    fn call(&self, operation: i32, data: &str, value: u64) -> Result<(), String> {
        let host = HOST.get().ok_or("Android player host is not installed")?;
        let mut env = host.vm.attach_current_thread().map_err(|e| e.to_string())?;
        let data = env.new_string(data).map_err(|e| e.to_string())?;
        let result = env.call_method(
            host.object.as_obj(),
            "dispatch",
            "(JILjava/lang/String;J)V",
            &[
                JValue::Long(self.token),
                JValue::Int(operation),
                JValue::Object(data.as_ref()),
                JValue::Long(value.min(i64::MAX as u64) as i64),
            ],
        );
        if let Err(error) = result {
            let _ = env.exception_clear();
            close(self.token);
            return Err(error.to_string());
        }
        Ok(())
    }
}
impl Player for AndroidPlayer {
    fn set_window(&mut self, window: Window) {
        let _ = self.call(operation::WINDOW, &crate::android_wire::encode(&window), 0);
    }
    fn play(&mut self) {
        let _ = self.call(operation::PLAY, "", 0);
    }
    fn pause(&mut self) {
        let _ = self.call(operation::PAUSE, "", 0);
    }
    fn seek(&mut self, ms: u64) {
        let _ = self.call(operation::SEEK, "", ms);
    }
    fn stop(&mut self) {
        let _ = self.call(operation::STOP, "", 0);
    }
    fn position_ms(&self) -> u64 {
        let Some(host) = HOST.get() else { return 0 };
        let Ok(mut env) = host.vm.attach_current_thread() else {
            return 0;
        };
        match env.call_method(
            host.object.as_obj(),
            "position",
            "(J)J",
            &[JValue::Long(self.token)],
        ) {
            Ok(value) => value.j().unwrap_or(0).max(0) as u64,
            Err(_) => {
                let _ = env.exception_clear();
                close(self.token);
                0
            }
        }
    }
}
impl Drop for AndroidPlayer {
    fn drop(&mut self) {
        close(self.token);
        let _ = self.call(operation::RELEASE, "", 0);
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_expo_modules_tapeplayer_TapePlayerHost_nativeInstall(
    env: JNIEnv,
    object: JObject,
) {
    if let (Ok(vm), Ok(object)) = (env.get_java_vm(), env.new_global_ref(object)) {
        let _ = HOST.set(Host { vm, object });
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_expo_modules_tapeplayer_TapePlayerHost_nativeEvent(
    mut env: JNIEnv,
    _object: JObject,
    token: jlong,
    kind: i32,
    id: jlong,
    generation: jlong,
    value: jlong,
    reason: JString,
) {
    if kind == event::CLOSED {
        close(token);
        return;
    }
    let id = id as u64;
    let generation = generation as u64;
    let event = match kind {
        event::WINDOW => PlayerEvent::Window {
            seq: id,
            applied: value != 0,
        },
        event::STARTED => PlayerEvent::Started { id, generation },
        event::ENDED => PlayerEvent::Ended { id, generation },
        event::FAILED => PlayerEvent::Failed {
            id,
            generation,
            reason: env
                .get_string(&reason)
                .map(|s| s.into())
                .unwrap_or_default(),
        },
        event::COMMAND => PlayerEvent::Command(match value {
            transport::PLAY => Command::Play,
            transport::PAUSE => Command::Pause,
            transport::NEXT => Command::Next,
            transport::PREVIOUS => Command::Previous,
            transport::SEEK => Command::Seek((id as i64).max(0) as u64),
            transport::STOP => Command::Stop,
            _ => return,
        }),
        event::INTERRUPTED => PlayerEvent::Interrupted(value != 0),
        _ => return,
    };
    if let Some(sender) = events()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .get(&token)
    {
        let _ = sender.send(event);
    }
}
