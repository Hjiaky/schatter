//! The functions `de.schatter.android.core.Native` declares.
//!
//! A panic must not cross into Java, where it would end the process: each
//! function catches its own and answers as if there were nothing.

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::{Arc, RwLock};
use std::time::Duration;

use jni::JNIEnv;
use jni::objects::{JByteArray, JClass, JFloatArray, JObject, JObjectArray, JString};
use jni::sys::{
    jboolean, jbyteArray, jfloat, jint, jintArray, jlong, jobject, jshortArray, jstring,
};

use schatter_core::Devices;

use crate::engine::{Config, Engine};
use crate::{pure, skin, sounds, voice};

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
/// `folder` and the 32 bytes of `key` are where this phone keeps what it is
/// in encrypted channels, and what that is sealed with; without them it is in
/// none.
#[unsafe(no_mangle)]
pub extern "system" fn Java_de_schatter_android_core_Native_start(
    mut env: JNIEnv,
    _: JClass,
    config: JString,
    folder: JString,
    key: JByteArray,
) -> jstring {
    #[cfg(target_os = "android")]
    android_logger::init_once(
        android_logger::Config::default()
            .with_max_level(log::LevelFilter::Info)
            .with_tag("schatter"),
    );
    let config = read(&mut env, &config).unwrap_or_default();
    let folder = read(&mut env, &folder);
    let key = (!key.is_null())
        .then(|| env.convert_byte_array(&key).ok())
        .flatten()
        .and_then(|key| <[u8; 32]>::try_from(key).ok());
    let started = quietly(Err("failed".into()), || {
        let mut config = serde_json::from_str::<Config>(&config).map_err(|e| e.to_string())?;
        if let (Some(folder), Some(key)) = (folder, key) {
            config.devices = Some(Devices::new("android", folder, Some(key)));
        }
        Engine::start(config)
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
        "identity_unlock" => pure::identity_unlock(&a, &b),
        "identity_export" => pure::identity_export(&a, &b),
        "identity_lock" => pure::identity_lock(&a, &b),
        "link" => pure::link(&a),
        "markup" => pure::markup(&a),
        "looks" => skin::facts(&a),
        "stars" => skin::stars_of(&a),
        "tiers" => skin::tiers(),
        "reel" => skin::throw(),
        "plan" => skin::plan(&a, &b),
        "tone" => sounds::tone(&a, &b),
        "id" => serde_json::json!({ "id": schatter_core::new_id().unwrap_or_default() }),
        _ => serde_json::Value::Null,
    });
    write(&mut env, &answer.to_string())
}

/// Sends an ephemeral message with its files, one array each. Null, or what
/// is wrong with it.
#[unsafe(no_mangle)]
pub extern "system" fn Java_de_schatter_android_core_Native_ephemeral(
    mut env: JNIEnv,
    _: JClass,
    cmd: JString,
    files: JObjectArray,
) -> jstring {
    let Some(engine) = engine() else {
        return write(&mut env, "not started");
    };
    let cmd = read(&mut env, &cmd).unwrap_or_default();
    let done = serde_json::from_str(&cmd)
        .map_err(|e| e.to_string())
        .and_then(|cmd| {
            let files = arrays(&mut env, &files).ok_or("the files cannot be taken")?;
            quietly(Err("failed".into()), || engine.ephemeral(cmd, files))
        });
    match done {
        Ok(()) => std::ptr::null_mut(),
        Err(why) => write(&mut env, &why),
    }
}

/// The bytes in `files`, if they are no more than one message carries.
fn arrays(env: &mut JNIEnv, files: &JObjectArray) -> Option<Vec<Vec<u8>>> {
    use schatter_core::ephemeral::{MAX_BYTES, MAX_FILES};
    let count = env.get_array_length(files).ok()?;
    if usize::try_from(count).ok()? > MAX_FILES {
        return None;
    }
    let mut out = Vec::new();
    let mut total = 0u64;
    for at in 0..count {
        let file = JByteArray::from(env.get_object_array_element(files, at).ok()?);
        total += u64::try_from(env.get_array_length(&file).ok()?).ok()?;
        if total > MAX_BYTES {
            return None;
        }
        out.push(env.convert_byte_array(&file).ok()?);
        // Up to eight megabytes each: not kept until the function is over.
        let _ = env.delete_local_ref(file);
    }
    Some(out)
}

/// Up to `len` bytes of a file of an ephemeral message; null once it is gone.
#[unsafe(no_mangle)]
pub extern "system" fn Java_de_schatter_android_core_Native_ephemeralRead(
    mut env: JNIEnv,
    _: JClass,
    server: JString,
    id: JString,
    file: jint,
    at: jlong,
    len: jint,
) -> jbyteArray {
    let null = std::ptr::null_mut();
    let (Some(server), Some(id)) = (read(&mut env, &server), read(&mut env, &id)) else {
        return null;
    };
    let (Ok(file), Ok(at), Ok(len)) = (
        usize::try_from(file),
        u64::try_from(at),
        usize::try_from(len),
    ) else {
        return null;
    };
    let read = engine().and_then(|e| quietly(None, || e.files.read(&server, &id, file, at, len)));
    read.and_then(|bytes| env.byte_array_from_slice(&bytes).ok())
        .map_or(null, |a| a.into_raw())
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

/// A picture out of a case, `w` by `h` colours (see [`skin::draw`]); null for what is none. Takes a while: not for the
/// thread that draws the screen.
#[unsafe(no_mangle)]
pub extern "system" fn Java_de_schatter_android_core_Native_skin(
    mut env: JNIEnv,
    _: JClass,
    tier: jint,
    seed: JString,
    heat: jint,
    w: jint,
    h: jint,
    foil: jboolean,
    small: jboolean,
) -> jintArray {
    let seed = read(&mut env, &seed).unwrap_or_default();
    let Some(points) = quietly(None, || {
        skin::draw((tier, seed, heat), (w, h), foil != 0, small != 0)
    }) else {
        return std::ptr::null_mut();
    };
    let Some(out) = i32::try_from(points.len())
        .ok()
        .and_then(|n| env.new_int_array(n).ok())
    else {
        return std::ptr::null_mut();
    };
    match env.set_int_array_region(&out, 0, &points) {
        Ok(()) => out.into_raw(),
        Err(_) => std::ptr::null_mut(),
    }
}

/// The sound of an opening (see [`skin::sound`]); null for what is none.
#[unsafe(no_mangle)]
pub extern "system" fn Java_de_schatter_android_core_Native_unbox(
    mut env: JNIEnv,
    _: JClass,
    reel: JString,
    won: JString,
    motion: jboolean,
    volume: jfloat,
) -> jshortArray {
    let reel = read(&mut env, &reel).unwrap_or_default();
    let won = read(&mut env, &won).unwrap_or_default();
    let Some(sound) = quietly(None, || skin::sound(&reel, &won, motion != 0, volume)) else {
        return std::ptr::null_mut();
    };
    let Some(out) = i32::try_from(sound.len())
        .ok()
        .and_then(|n| env.new_short_array(n).ok())
    else {
        return std::ptr::null_mut();
    };
    match env.set_short_array_region(&out, 0, &sound) {
        Ok(()) => out.into_raw(),
        Err(_) => std::ptr::null_mut(),
    }
}
