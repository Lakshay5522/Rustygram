//! JNI boundary.
//!
//! Every exported function follows the same shape: unwrap the arguments, do the
//! work, and convert any failure into a return value plus a readable message in
//! `nativeLastError`. No panic is allowed to cross into Kotlin — a panic across
//! an FFI boundary is undefined behaviour, so every entry point catches it.
//!
//! The core itself lives on its own thread (`core.rs`), so these calls only
//! touch channels and a queue; none of them block on TDLib or SQLite.

mod cache;
mod core;
mod error;
mod model;
mod tdlib;
mod worker;

use crate::core::{Config, Core};
use jni::objects::{JObject, JString};
use jni::sys::{jboolean, jint, jlong, jstring, JNI_FALSE, JNI_TRUE};
use jni::JNIEnv;
use once_cell::sync::Lazy;
use serde_json::Value;
use std::collections::HashMap;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::{Arc, Mutex};

static CORES: Lazy<Mutex<HashMap<i64, Arc<Core>>>> = Lazy::new(|| Mutex::new(HashMap::new()));
static NEXT_HANDLE: AtomicI64 = AtomicI64::new(1);
static LAST_ERROR: Lazy<Mutex<String>> = Lazy::new(|| Mutex::new(String::new()));

fn set_error(msg: &str) {
    if let Ok(mut e) = LAST_ERROR.lock() {
        *e = msg.to_string();
    }
}

fn lookup(handle: i64) -> std::result::Result<Arc<Core>, String> {
    let map = CORES.lock().map_err(|_| "registry poisoned".to_string())?;
    map.get(&handle)
        .cloned()
        .ok_or_else(|| format!("unknown core handle {handle}"))
}

fn jstr<'local>(env: &mut JNIEnv<'local>, value: &str) -> jstring {
    match env.new_string(value) {
        Ok(s) => s.into_raw(),
        Err(_) => std::ptr::null_mut(),
    }
}

fn read_jstring<'local>(
    env: &mut JNIEnv<'local>,
    value: &JString<'local>,
) -> std::result::Result<String, String> {
    env.get_string(value)
        .map(|s| -> String { s.into() })
        .map_err(|e| format!("cannot read Java string: {e}"))
}

// ---------------------------------------------------------------------------
// nativeInit
// ---------------------------------------------------------------------------

fn init_impl<'local>(
    env: &mut JNIEnv<'local>,
    config_dir: &JString<'local>,
    files_dir: &JString<'local>,
    config_json: &JString<'local>,
) -> std::result::Result<jlong, String> {
    let db_dir = read_jstring(env, config_dir)?;
    let files = read_jstring(env, files_dir)?;
    let raw = read_jstring(env, config_json)?;

    let v: Value = serde_json::from_str(&raw)
        .map_err(|e| format!("config JSON is malformed: {e}"))?;

    let mut config = Config::from_json(&v).map_err(|e| e.to_string())?;
    config.database_dir = db_dir;
    config.files_dir = files;

    let core = Arc::new(Core::start(config).map_err(|e| e.to_string())?);
    let handle = NEXT_HANDLE.fetch_add(1, Ordering::SeqCst);
    CORES
        .lock()
        .map_err(|_| "registry poisoned".to_string())?
        .insert(handle, core);
    Ok(handle)
}

/// `nativeInit(configDir, filesDir, configJson) -> handle` (0 on failure).
#[no_mangle]
pub extern "system" fn Java_com_rustgram_app_core_CoreBridge_nativeInit<'local>(
    mut env: JNIEnv<'local>,
    _this: JObject<'local>,
    config_dir: JString<'local>,
    files_dir: JString<'local>,
    config_json: JString<'local>,
) -> jlong {
    match catch_unwind(AssertUnwindSafe(|| {
        init_impl(&mut env, &config_dir, &files_dir, &config_json)
    })) {
        Ok(Ok(handle)) => handle,
        Ok(Err(e)) => {
            set_error(&e);
            0
        }
        Err(_) => {
            set_error("panic in nativeInit");
            0
        }
    }
}

// ---------------------------------------------------------------------------
// nativeSend
// ---------------------------------------------------------------------------

fn send_impl(handle: i64, json: &str) -> std::result::Result<(), String> {
    let core = lookup(handle)?;
    let v: Value = serde_json::from_str(json).map_err(|e| format!("bad command JSON: {e}"))?;
    core.dispatch_json(&v)
}

/// `nativeSend(handle, commandJson) -> true` when the command was queued.
#[no_mangle]
pub extern "system" fn Java_com_rustgram_app_core_CoreBridge_nativeSend<'local>(
    mut env: JNIEnv<'local>,
    _this: JObject<'local>,
    handle: jlong,
    command_json: JString<'local>,
) -> jboolean {
    let result = catch_unwind(AssertUnwindSafe(|| {
        let json = read_jstring(&mut env, &command_json)?;
        send_impl(handle, &json)
    }));
    match result {
        Ok(Ok(())) => JNI_TRUE,
        Ok(Err(e)) => {
            set_error(&e);
            JNI_FALSE
        }
        Err(_) => {
            set_error("panic in nativeSend");
            JNI_FALSE
        }
    }
}

// ---------------------------------------------------------------------------
// nativePoll
// ---------------------------------------------------------------------------

fn poll_impl(handle: i64, timeout_ms: jint) -> std::result::Result<Option<String>, String> {
    let core = lookup(handle)?;
    let timeout = timeout_ms.max(0) as u64;
    let events = core.drain_events(timeout, 256);
    if events.is_empty() {
        return Ok(None);
    }
    Ok(Some(format!("[{}]", events.join(","))))
}

/// `nativePoll(handle, timeoutMs) -> JSON array of events`, or null if idle.
#[no_mangle]
pub extern "system" fn Java_com_rustgram_app_core_CoreBridge_nativePoll<'local>(
    mut env: JNIEnv<'local>,
    _this: JObject<'local>,
    handle: jlong,
    timeout_ms: jint,
) -> jstring {
    let result = catch_unwind(AssertUnwindSafe(|| poll_impl(handle, timeout_ms)));
    match result {
        Ok(Ok(Some(batch))) => jstr(&mut env, &batch),
        Ok(Ok(None)) => std::ptr::null_mut(),
        Ok(Err(e)) => {
            set_error(&e);
            std::ptr::null_mut()
        }
        Err(_) => {
            set_error("panic in nativePoll");
            std::ptr::null_mut()
        }
    }
}

// ---------------------------------------------------------------------------
// nativeRelease / nativeLastError / nativeVersion
// ---------------------------------------------------------------------------

/// `nativeRelease(handle)` — stops the worker thread and frees the core.
#[no_mangle]
pub extern "system" fn Java_com_rustgram_app_core_CoreBridge_nativeRelease<'local>(
    _env: JNIEnv<'local>,
    _this: JObject<'local>,
    handle: jlong,
) {
    let _ = catch_unwind(AssertUnwindSafe(|| {
        if let Ok(mut map) = CORES.lock() {
            if let Some(core) = map.remove(&handle) {
                core.shutdown();
            }
        }
    }));
}

/// `nativeLastError() -> String` — the last failure reported by this layer.
#[no_mangle]
pub extern "system" fn Java_com_rustgram_app_core_CoreBridge_nativeLastError<'local>(
    mut env: JNIEnv<'local>,
    _this: JObject<'local>,
) -> jstring {
    let msg = LAST_ERROR
        .lock()
        .map(|e| e.clone())
        .unwrap_or_else(|_| "unknown".to_string());
    jstr(&mut env, &msg)
}

/// `nativeVersion() -> String` — build stamp shown in the app's settings row
/// and used to confirm the installed APK matches the source.
#[no_mangle]
pub extern "system" fn Java_com_rustgram_app_core_CoreBridge_nativeVersion<'local>(
    mut env: JNIEnv<'local>,
    _this: JObject<'local>,
) -> jstring {
    let v = format!("core {} ({})", env!("CARGO_PKG_VERSION"), BUILD_STAMP);
    jstr(&mut env, &v)
}

const BUILD_STAMP: &str = "2026-12-18";
