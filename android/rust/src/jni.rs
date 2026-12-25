//! The functions `de.schatter.android.core.Native` declares.
//!
//! A panic must not cross into Java, where it would end the process: each
//! function catches its own and answers as if there were nothing.

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::{Arc, RwLock};
use std::time::Duration;

use jni::JNIEnv;
use jni::objects::{JClass, JFloatArray, JObject, JString};
use jni::sys::{jint, jobject, jstring};

use crate::engine::{Config, Engine};
use crate::{pure, sounds, voice};

/// The one engine of the app. Held here and not as a number in Java: there
/// is no number that could be wrong.
static ENGINE: RwLock<Option<Arc<Engine>>> = RwLock::new(None);

fn engine() -> Option<Arc<Engine>> {
    ENGINE.read().unwrap_or_else(|e| e.into_inner()).clone()
}

fn read(env: &mut JNIEnv, text: &JString) -> Option<String> {
    if text.is_null() {
        return None;
    }
    env.get_string(text).ok().map(Into::into)
}

fn write(env: &mut JNIEnv, text: &str) -> jstring {
    env.new_string(text)
        .map_or(std::ptr::null_mut(), |s| s.into_raw())
}

fn quietly<T>(or: T, f: impl FnOnce() -> T) -> T {
    catch_unwind(AssertUnwindSafe(f)).unwrap_or_else(|_| {
        log::error!("something failed that must not");
        or
    })
}

/// Starts the engine, in place of one that runs. Null, or what went wrong.
#[unsafe(no_mangle)]
pub extern "system" fn Java_de_schatter_android_core_Native_start(
    mut env: JNIEnv,
    _: JClass,
    config: JString,
) -> jstring {
    #[cfg(target_os = "android")]
    android_logger::init_once(
        android_logger::Config::default()
            .with_max_level(log::LevelFilter::Info)
            .with_tag("schatter"),
    );
    let config = read(&mut env, &config).unwrap_or_default();
    let started = quietly(Err("failed".into()), || {
        serde_json::from_str::<Config>(&config)
            .map_err(|e| e.to_string())
            .and_then(Engine::start)
    });
    match started {
        Ok(engine) => {
            let old = ENGINE
                .write()
                .unwrap_or_else(|e| e.into_inner())
                .replace(Arc::new(engine));
            drop(old);
            std::ptr::null_mut()
        }
        Err(why) => write(&mut env, &why),
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_de_schatter_android_core_Native_stop(_: JNIEnv, _: JClass) {
    let old = ENGINE.write().unwrap_or_else(|e| e.into_inner()).take();
    quietly((), || drop(old));
}

/// Does what a command says. Null, or what is wrong with it.
#[unsafe(no_mangle)]
pub extern "system" fn Java_de_schatter_android_core_Native_send(
    mut env: JNIEnv,
    _: JClass,
    cmd: JString,
) -> jstring {
    let Some(engine) = engine() else {
        return write(&mut env, "not started");
    };
    let cmd = read(&mut env, &cmd).unwrap_or_default();
    match serde_json::from_str(&cmd) {
        Ok(cmd) => {
            engine.send(cmd);
            std::ptr::null_mut()
        }
        Err(e) => write(&mut env, &e.to_string()),
    }
}

/// The next update, waiting for it for `millis` at most; null if none came.
#[unsafe(no_mangle)]
pub extern "system" fn Java_de_schatter_android_core_Native_next(
    mut env: JNIEnv,
    _: JClass,
    millis: jint,
) -> jstring {
    let within = Duration::from_millis(u64::try_from(millis).unwrap_or(0));
    match engine().and_then(|e| quietly(None, || e.next(within))) {
        Some(text) => write(&mut env, &text),
        None => std::ptr::null_mut(),
    }
}

/// Asks one of the questions of [`pure`].
#[unsafe(no_mangle)]
pub extern "system" fn Java_de_schatter_android_core_Native_ask(
    mut env: JNIEnv,
    _: JClass,
    what: JString,
    a: JString,
    b: JString,
) -> jstring {
    let what = read(&mut env, &what).unwrap_or_default();
    let a = read(&mut env, &a).unwrap_or_default();
    let b = read(&mut env, &b).unwrap_or_default();
    let answer = quietly(serde_json::Value::Null, || match what.as_str() {
        "identity_new" => pure::identity_new(&a),
        "identity_of" => pure::identity_of(&a, &b),
        "identity_import" => pure::identity_import(&a),
        "identity_export" => pure::identity_export(&a, &b),
        "link" => pure::link(&a),
        "markup" => pure::markup(&a),
        "tone" => sounds::tone(&a, &b),
        "id" => serde_json::json!({ "id": schatter_core::new_id().unwrap_or_default() }),
        _ => serde_json::Value::Null,
    });
    write(&mut env, &answer.to_string())
}

/// 20 ms of the microphone.
#[unsafe(no_mangle)]
pub extern "system" fn Java_de_schatter_android_core_Native_mic(
    env: JNIEnv,
    _: JClass,
    samples: JFloatArray,
) {
    let mut frame = [0f32; voice::FRAME];
    if env.get_array_length(&samples).ok() != Some(voice::FRAME as i32)
        || env.get_float_array_region(&samples, 0, &mut frame).is_err()
    {
        return;
    }
    if let Some(engine) = engine() {
        quietly((), || engine.sound.mic(&frame));
    }
}

/// Fills `out`, 20 ms of two channels, with what is to be heard.
#[unsafe(no_mangle)]
pub extern "system" fn Java_de_schatter_android_core_Native_speaker(
    env: JNIEnv,
    _: JClass,
    out: JFloatArray,
) {
    let mut frame = [0f32; voice::FRAME * 2];
    if env.get_array_length(&out).ok() != Some(frame.len() as i32) {
        return;
    }
    if let Some(engine) = engine() {
        quietly((), || engine.sound.speaker(&mut frame));
    }
    let _ = env.set_float_array_region(&out, 0, &frame);
}

/// The next picture of a watched screen, waiting for it for `millis` at
/// most and never longer than a second; null if none came.
#[unsafe(no_mangle)]
pub extern "system" fn Java_de_schatter_android_core_Native_picture(
    mut env: JNIEnv,
    _: JClass,
    millis: jint,
) -> jobject {
    let within = Duration::from_millis(u64::try_from(millis).unwrap_or(0));
    let picture = engine().and_then(|e| quietly(None, || e.sound.picture(within)));
    let Some(picture) = picture else {
        return std::ptr::null_mut();
    };
    let mut made = || -> jni::errors::Result<jobject> {
        let user = env.new_string(&picture.user)?;
        let mime = env.new_string(picture.mime)?;
        let data = env.byte_array_from_slice(&picture.data)?;
        let made = env.new_object(
            "de/schatter/android/core/ScreenPicture",
            "(Ljava/lang/String;Ljava/lang/String;Z[B)V",
            &[
                (&user).into(),
                (&mime).into(),
                picture.key.into(),
                (&JObject::from(data)).into(),
            ],
        )?;
        Ok(made.into_raw())
    };
    made().unwrap_or_else(|e| {
        // Most likely there is no memory for it: the next one may fit.
        log::error!("a picture was not handed over: {e}");
        let _ = env.exception_clear();
        if let Some(engine) = engine() {
            engine.sound.lost(&picture.user);
        }
        std::ptr::null_mut()
    })
}
