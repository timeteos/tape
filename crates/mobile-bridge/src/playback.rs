use jni::objects::{GlobalRef, JObject, JValue};
use jni::{JNIEnv, JavaVM};
use std::sync::OnceLock;
use tape_playback::{AudioBackend, PlaybackError, ResolvedPlaybackSource, ResolvedTrack};

static MEDIA3: OnceLock<AndroidMedia3Handle> = OnceLock::new();

struct AndroidMedia3Handle {
    vm: JavaVM,
    module: GlobalRef,
}

pub fn install_android_media3_bridge(env: &mut JNIEnv, module: JObject) -> Result<(), String> {
    let vm = env
        .get_java_vm()
        .map_err(|error| format!("failed to get Java VM: {error}"))?;
    let module = env
        .new_global_ref(module)
        .map_err(|error| format!("failed to retain TapeMobileBridge module: {error}"))?;

    let _ = MEDIA3.set(AndroidMedia3Handle { vm, module });
    Ok(())
}

pub struct AndroidMedia3AudioBackend;

impl AndroidMedia3AudioBackend {
    pub fn new() -> Self {
        Self
    }
}

impl AudioBackend for AndroidMedia3AudioBackend {
    fn load(&mut self, track: &ResolvedTrack, start_position_ms: u64) -> Result<(), PlaybackError> {
        let path = match &track.source {
            ResolvedPlaybackSource::LocalPath(path) => path,
        };

        let duration_ms = track.duration_ms.map(|value| value as i64).unwrap_or(-1);
        call_media3(|env, module| {
            let path = env.new_string(path.to_string_lossy()).map_err(jni_error)?;
            let title = env.new_string(&track.title).map_err(jni_error)?;
            let artist = env.new_string(&track.artist_name).map_err(jni_error)?;
            env.call_method(
                module,
                "media3Load",
                "(Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;JJ)V",
                &[
                    JValue::Object(&path),
                    JValue::Object(&title),
                    JValue::Object(&artist),
                    JValue::Long(duration_ms),
                    JValue::Long(start_position_ms as i64),
                ],
            )
            .map_err(|error| {
                PlaybackError::audio_backend(format!("Media3 media3Load failed: {error}"))
            })?;
            Ok(())
        })
    }

    fn play(&mut self) -> Result<(), PlaybackError> {
        call_no_args("media3Play")
    }

    fn pause(&mut self) -> Result<(), PlaybackError> {
        call_no_args("media3Pause")
    }

    fn stop(&mut self) -> Result<(), PlaybackError> {
        call_no_args("media3Stop")
    }

    fn seek(&mut self, position_ms: u64) -> Result<u64, PlaybackError> {
        call_media3(|env, module| {
            env.call_method(
                module,
                "media3Seek",
                "(J)V",
                &[JValue::Long(position_ms as i64)],
            )
            .map_err(|error| {
                PlaybackError::audio_backend(format!("Media3 media3Seek failed: {error}"))
            })?;
            Ok(())
        })?;
        Ok(self.position_ms())
    }

    fn position_ms(&self) -> u64 {
        call_long("media3PositionMs", "()J").unwrap_or(0)
    }

    fn is_finished(&self) -> bool {
        call_bool("media3IsFinished", "()Z").unwrap_or(false)
    }
}

fn handle() -> Result<&'static AndroidMedia3Handle, PlaybackError> {
    MEDIA3.get().ok_or_else(|| {
        PlaybackError::audio_backend("Android Media3 bridge was not installed before playback")
    })
}

fn call_media3(
    f: impl FnOnce(&mut JNIEnv, &JObject) -> Result<(), PlaybackError>,
) -> Result<(), PlaybackError> {
    let handle = handle()?;
    let mut env = handle.vm.attach_current_thread().map_err(|error| {
        PlaybackError::audio_backend(format!("attach JNI thread failed: {error}"))
    })?;
    f(&mut env, handle.module.as_obj())
}

fn call_no_args(name: &str) -> Result<(), PlaybackError> {
    call_media3(|env, module| {
        env.call_method(module, name, "()V", &[]).map_err(|error| {
            PlaybackError::audio_backend(format!("Media3 {name} failed: {error}"))
        })?;
        Ok(())
    })
}

fn call_long(name: &str, sig: &str) -> Result<u64, PlaybackError> {
    let handle = handle()?;
    let mut env = handle.vm.attach_current_thread().map_err(|error| {
        PlaybackError::audio_backend(format!("attach JNI thread failed: {error}"))
    })?;
    let value = env
        .call_method(handle.module.as_obj(), name, sig, &[])
        .map_err(|error| PlaybackError::audio_backend(format!("Media3 {name} failed: {error}")))?
        .j()
        .map_err(|error| {
            PlaybackError::audio_backend(format!("Media3 {name} returned invalid long: {error}"))
        })?;
    Ok(value.max(0) as u64)
}

fn call_bool(name: &str, sig: &str) -> Result<bool, PlaybackError> {
    let handle = handle()?;
    let mut env = handle.vm.attach_current_thread().map_err(|error| {
        PlaybackError::audio_backend(format!("attach JNI thread failed: {error}"))
    })?;
    env.call_method(handle.module.as_obj(), name, sig, &[])
        .map_err(|error| PlaybackError::audio_backend(format!("Media3 {name} failed: {error}")))?
        .z()
        .map_err(|error| {
            PlaybackError::audio_backend(format!("Media3 {name} returned invalid bool: {error}"))
        })
}

fn jni_error(error: jni::errors::Error) -> PlaybackError {
    PlaybackError::audio_backend(format!("JNI error: {error}"))
}
